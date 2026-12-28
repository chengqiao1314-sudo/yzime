//! 候选窗：轻量 GDI 窗口，资源启动时创建并复用。

use std::cell::RefCell;
use std::ffi::c_void;

use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::config::Config;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn mul_div(a: i32, b: i32, c: i32) -> i32 {
    ((a as i64 * b as i64 + (c as i64) / 2) / c as i64) as i32
}

thread_local! {
    static VIEW: RefCell<Option<CandView>> = const { RefCell::new(None) };
}

#[derive(Debug, Clone)]
pub struct CandItem {
    pub text: String,
    pub x0: i32,
    pub x1: i32,
}

pub struct CandView {
    pub hwnd: HWND,
    font: HFONT,
    bg: HBRUSH,
    sel_bg: HBRUSH,
    border: HBRUSH,
    text_color: u32,
    sel_text_color: u32,
    code_color: u32,
    dpi: u32,
    /// 窗口左右外边距
    pad_x: i32,
    /// 窗口上下外边距
    pad_y: i32,
    /// 候选之间的间距
    gap: i32,
    /// 选中高亮块相对文字的左右内边距
    item_pad_x: i32,
    /// 编码行与候选行之间的间距
    row_gap: i32,
    /// 边框宽度（物理像素，0 表示无边框）
    border_w: i32,
    /// 字体实际行高（含内部行距），避免按字符高度裁剪文字
    line_h: i32,
    /// 每行绘制高度（行高 + 上下内边距，让文字与高亮块留白）
    row_h: i32,
    preedit: String,
    items: Vec<CandItem>,
    selected: usize,
    width: i32,
    height: i32,
}

const CLASS_NAME: &str = "YzimeNativeCandidate";

unsafe extern "system" fn cand_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_PAINT => {
            VIEW.with(|v| {
                if let Some(view) = v.borrow().as_ref() {
                    view.paint(hwnd);
                }
            });
            0
        }
        WM_ERASEBKGND => 1,
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

impl CandView {
    pub fn create(cfg: &Config) -> bool {
        unsafe {
            let hinst = GetModuleHandleW(std::ptr::null());
            let cls = wide(CLASS_NAME);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(cand_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: std::ptr::null_mut(),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: cls.as_ptr(),
                hIconSm: std::ptr::null_mut(),
            };
            let atom = RegisterClassExW(&wc);
            if atom == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return false;
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                cls.as_ptr(),
                wide("Yzime").as_ptr(),
                WS_POPUP,
                0,
                0,
                10,
                10,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinst,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return false;
            }
            let dpi = GetDpiForWindow(hwnd).max(96);
            let font_h = mul_div(cfg.font_size, dpi as i32, 72).max(12);
            let face = wide(&cfg.font_name);
            let font = CreateFontW(
                -font_h,
                0,
                0,
                0,
                FW_NORMAL as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32,
                DEFAULT_PITCH as u32,
                face.as_ptr(),
            );
            if font.is_null() {
                return false;
            }
            // 取字体的真实行高（TEXTMETRIC.tmHeight 含内部行距），
            // 仅用字号算出的字符高度会导致拼音行与候选行底部被截断。
            let line_h = {
                let mut tm: TEXTMETRICW = std::mem::zeroed();
                let screen = GetDC(std::ptr::null_mut());
                let measured = if !screen.is_null() {
                    let old = SelectObject(screen, font as HGDIOBJ);
                    let ok = GetTextMetricsW(screen, &mut tm) != 0;
                    SelectObject(screen, old);
                    ReleaseDC(std::ptr::null_mut(), screen);
                    ok
                } else {
                    false
                };
                if measured {
                    (tm.tmHeight + tm.tmExternalLeading).max(font_h)
                } else {
                    font_h
                }
            };
            let bg = CreateSolidBrush(cfg.bg);
            let sel_bg = CreateSolidBrush(cfg.focus_bg);
            let border = CreateSolidBrush(cfg.border);
            let pad_x = mul_div(cfg.pad_x.max(0), dpi as i32, 96);
            let pad_y = mul_div(cfg.pad_y.max(0), dpi as i32, 96);
            let gap = mul_div(cfg.gap.max(0), dpi as i32, 96);
            let item_pad_x = mul_div(cfg.item_pad_x.max(0), dpi as i32, 96);
            let row_gap = mul_div(cfg.row_gap.max(0), dpi as i32, 96);
            let row_h = line_h + mul_div(cfg.row_pad_y.max(0), dpi as i32, 96);
            let bw_logical = cfg.border_width.clamp(0, 6);
            let border_w = if bw_logical > 0 {
                mul_div(bw_logical, dpi as i32, 96).max(1)
            } else {
                0
            };
            let view = CandView {
                hwnd,
                font,
                bg,
                sel_bg,
                border,
                text_color: cfg.text,
                sel_text_color: cfg.focus_text,
                code_color: cfg.code_color,
                dpi,
                pad_x,
                pad_y,
                gap,
                item_pad_x,
                row_gap,
                border_w,
                line_h,
                row_h,
                preedit: String::new(),
                items: Vec::new(),
                selected: 0,
                width: 0,
                height: 0,
            };
            VIEW.with(|v| *v.borrow_mut() = Some(view));
            true
        }
    }

    /// 重建候选窗（字体/字号/配色变化后热重载）。
    pub fn recreate(cfg: &Config) -> bool {
        VIEW.with(|v| {
            *v.borrow_mut() = None;
        });
        Self::create(cfg)
    }

    pub fn hwnd() -> Option<HWND> {
        VIEW.with(|v| v.borrow().as_ref().map(|x| x.hwnd))
    }

    pub fn update(preedit: &str, items: &[String], selected: usize, caret: (i32, i32)) {
        let hwnd = VIEW.with(|v| {
            if let Some(view) = v.borrow_mut().as_mut() {
                view.layout_and_show(preedit, items, selected, caret);
                Some(view.hwnd)
            } else {
                None
            }
        });
        if let Some(h) = hwnd {
            unsafe {
                UpdateWindow(h);
            }
        }
    }

    pub fn hide() {
        if let Some(h) = Self::hwnd() {
            unsafe {
                ShowWindow(h, SW_HIDE);
            }
        }
    }

    fn layout_and_show(&mut self, preedit: &str, items: &[String], selected: usize, caret: (i32, i32)) {
        unsafe {
            let hdc = GetDC(self.hwnd);
            if hdc.is_null() {
                return;
            }
            let old = SelectObject(hdc, self.font as HGDIOBJ);
            let text_left = self.pad_x + self.item_pad_x;
            let mut x = text_left;
            let mut layout = Vec::with_capacity(items.len());
            for t in items {
                // 右侧多留 2px，避免 ClearType 字形右缘略微超出测量宽度
                let tw = measure_text(hdc, t).max(self.line_h / 2) + 2;
                layout.push(CandItem {
                    text: t.clone(),
                    x0: x,
                    x1: x + tw,
                });
                x += tw + self.gap;
            }
            let pre_w = measure_text(hdc, preedit);
            SelectObject(hdc, old);
            ReleaseDC(self.hwnd, hdc);

            let last_x1 = layout
                .last()
                .map(|it| it.x1)
                .unwrap_or(text_left);
            let width = (last_x1 + self.item_pad_x + self.pad_x)
                .max(pre_w + text_left * 2)
                .max(text_left * 2 + self.line_h);
            let height = if layout.is_empty() {
                self.pad_y * 2 + self.row_h
            } else {
                self.pad_y * 2 + self.row_h * 2 + self.row_gap
            };

            self.preedit = preedit.to_string();
            self.items = layout;
            self.selected = selected;
            self.width = width;
            self.height = height;

            // 定位到光标附近，并限制在显示器工作区内
            let mut px = caret.0;
            let mut py = caret.1 + mul_div(6, self.dpi as i32, 96);
            if let Some((left, top, right, bottom)) = work_area(caret.0, caret.1) {
                if px + width > right {
                    px = right - width;
                }
                if px < left {
                    px = left;
                }
                if py + height > bottom {
                    py = caret.1 - height - mul_div(28, self.dpi as i32, 96);
                }
                if py < top {
                    py = top;
                }
            }
            SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                px,
                py,
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            InvalidateRect(self.hwnd, std::ptr::null(), 0);
        }
    }

    unsafe fn paint(&self, hwnd: HWND) {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let hdc = BeginPaint(hwnd, &mut ps);
        if hdc.is_null() {
            return;
        }
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut rc);
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;
        let mem = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old_bmp = SelectObject(mem, bmp as HGDIOBJ);
        let old_font = SelectObject(mem, self.font as HGDIOBJ);
        FillRect(mem, &rc, self.bg);
        SetBkMode(mem, TRANSPARENT as i32);

        // 编码行
        SetTextColor(mem, self.code_color);
        let pre = wide(&self.preedit);
        let text_left = self.pad_x + self.item_pad_x;
        let mut r = RECT {
            left: text_left,
            top: self.pad_y,
            right: w - text_left,
            bottom: self.pad_y + self.row_h,
        };
        DrawTextW(
            mem,
            pre.as_ptr(),
            -1,
            &mut r,
            DT_SINGLELINE | DT_VCENTER | DT_LEFT | DT_NOPREFIX,
        );

        // 候选行
        let row_top = self.pad_y + self.row_h + self.row_gap;
        for (i, item) in self.items.iter().enumerate() {
            let mut r = RECT {
                left: item.x0,
                top: row_top,
                right: item.x1,
                bottom: row_top + self.row_h,
            };
            if i == self.selected {
                // 高亮块比文字左右各宽出 item_pad_x，上下由 row_h 留白
                let hl = RECT {
                    left: item.x0 - self.item_pad_x,
                    top: row_top,
                    right: item.x1 + self.item_pad_x,
                    bottom: row_top + self.row_h,
                };
                FillRect(mem, &hl, self.sel_bg);
                SetTextColor(mem, self.sel_text_color);
            } else {
                SetTextColor(mem, self.text_color);
            }
            let t = wide(&item.text);
            DrawTextW(
                mem,
                t.as_ptr(),
                -1,
                &mut r,
                DT_SINGLELINE | DT_VCENTER | DT_LEFT | DT_NOPREFIX,
            );
        }

        // 可配置边框宽度（逐圈描边）
        for i in 0..self.border_w {
            let r = RECT {
                left: rc.left + i,
                top: rc.top + i,
                right: rc.right - i,
                bottom: rc.bottom - i,
            };
            if r.right > r.left && r.bottom > r.top {
                FrameRect(mem, &r, self.border);
            }
        }
        let _ = BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
        SelectObject(mem, old_font);
        SelectObject(mem, old_bmp);
        DeleteObject(bmp as HGDIOBJ);
        DeleteDC(mem);
        EndPaint(hwnd, &ps);
    }
}

impl Drop for CandView {
    fn drop(&mut self) {
        unsafe {
            if !self.hwnd.is_null() {
                DestroyWindow(self.hwnd);
            }
            if !self.font.is_null() {
                DeleteObject(self.font as HGDIOBJ);
            }
            if !self.bg.is_null() {
                DeleteObject(self.bg as HGDIOBJ);
            }
            if !self.sel_bg.is_null() {
                DeleteObject(self.sel_bg as HGDIOBJ);
            }
            if !self.border.is_null() {
                DeleteObject(self.border as HGDIOBJ);
            }
        }
    }
}

unsafe fn measure_text(hdc: HDC, s: &str) -> i32 {
    let w = wide(s);
    let mut size = SIZE { cx: 0, cy: 0 };
    if GetTextExtentPoint32W(hdc, w.as_ptr(), s.encode_utf16().count() as i32, &mut size) != 0 {
        size.cx
    } else {
        0
    }
}

/// 返回光标所在显示器的工作区 (left, top, right, bottom)。
pub fn work_area(x: i32, y: i32) -> Option<(i32, i32, i32, i32)> {
    unsafe {
        let pt = windows_sys::Win32::Foundation::POINT { x, y };
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        if mon.is_null() {
            return None;
        }
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(mon, &mut mi) == 0 {
            return None;
        }
        Some((
            mi.rcWork.left,
            mi.rcWork.top,
            mi.rcWork.right,
            mi.rcWork.bottom,
        ))
    }
}

/// 获取当前前台窗口的光标屏幕坐标；失败时回退鼠标位置。
pub fn caret_pos() -> (i32, i32) {
    unsafe {
        let mut gti: GUITHREADINFO = std::mem::zeroed();
        gti.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
        if GetGUIThreadInfo(0, &mut gti) != 0 && !gti.hwndCaret.is_null() {
            let mut pt = windows_sys::Win32::Foundation::POINT {
                x: gti.rcCaret.left,
                y: gti.rcCaret.bottom,
            };
            if ClientToScreen(gti.hwndCaret, &mut pt) != 0 {
                return (pt.x, pt.y);
            }
        }
        let mut pt = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
        if GetCursorPos(&mut pt) != 0 {
            return (pt.x, pt.y);
        }
        (0, 0)
    }
}

pub fn _unused(_: *mut c_void) {}
