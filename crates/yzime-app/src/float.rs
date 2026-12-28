//! 悬浮状态图标：始终置顶的小方块，显示当前状态（中/英/停）。
//!
//! 左键点击切换中/英；右键弹出与托盘相同的菜单；按住可拖动位置。
//! 窗口使用 WS_EX_NOACTIVATE，点击不会抢占当前输入焦点。

use std::cell::RefCell;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::view::{wide, work_area};

/// 悬浮窗向宿主窗口发送的动作消息（wparam: 1=切换中英，2=弹出菜单）
pub const WM_FLOAT_ACTION: u32 = WM_APP + 3;
pub const FLOAT_ACT_TOGGLE_ZH: usize = 1;
pub const FLOAT_ACT_MENU: usize = 2;

const CLASS_NAME: &str = "YzimeNativeFloat";
const BG_ZH: u32 = 0x00589A2Eu32;
const BG_EN: u32 = 0x00C87834u32;
const BG_OFF: u32 = 0x006E6E6Eu32;
const BORDER: u32 = 0x0030303030u32;

fn mul_div(a: i32, b: i32, c: i32) -> i32 {
    ((a as i64 * b as i64 + (c as i64) / 2) / c as i64) as i32
}

struct FloatState {
    hwnd: HWND,
    host: HWND,
    font: HFONT,
    chinese: bool,
    enabled: bool,
    dragging: bool,
    moved: bool,
    start_cursor: (i32, i32),
    start_win: (i32, i32),
}

thread_local! {
    static FLOAT: RefCell<Option<FloatState>> = const { RefCell::new(None) };
}

unsafe extern "system" fn float_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_LBUTTONDOWN => {
            FLOAT.with(|f| {
                if let Some(st) = f.borrow_mut().as_mut() {
                    let mut cur = POINT { x: 0, y: 0 };
                    GetCursorPos(&mut cur);
                    let mut rc: RECT = std::mem::zeroed();
                    GetWindowRect(hwnd, &mut rc);
                    st.dragging = true;
                    st.moved = false;
                    st.start_cursor = (cur.x, cur.y);
                    st.start_win = (rc.left, rc.top);
                    SetCapture(hwnd);
                }
            });
            0
        }
        WM_MOUSEMOVE => FLOAT.with(|f| {
            let mut borrow = f.borrow_mut();
            let Some(st) = borrow.as_mut() else {
                return 0;
            };
            if !st.dragging {
                return 0;
            }
            let mut cur = POINT { x: 0, y: 0 };
            GetCursorPos(&mut cur);
            let dx = cur.x - st.start_cursor.0;
            let dy = cur.y - st.start_cursor.1;
            if dx.abs() + dy.abs() > 2 {
                st.moved = true;
                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    st.start_win.0 + dx,
                    st.start_win.1 + dy,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            0
        }),
        WM_LBUTTONUP => {
            let (moved, host) = FLOAT.with(|f| {
                if let Some(st) = f.borrow_mut().as_mut() {
                    let moved = st.moved;
                    st.dragging = false;
                    st.moved = false;
                    ReleaseCapture();
                    (moved, st.host)
                } else {
                    (true, std::ptr::null_mut())
                }
            });
            if !moved && !host.is_null() {
                PostMessageW(host, WM_FLOAT_ACTION, FLOAT_ACT_TOGGLE_ZH, 0);
            }
            0
        }
        WM_RBUTTONUP => {
            let host = FLOAT.with(|f| {
                f.borrow()
                    .as_ref()
                    .map(|st| st.host)
                    .unwrap_or(std::ptr::null_mut())
            });
            if !host.is_null() {
                PostMessageW(host, WM_FLOAT_ACTION, FLOAT_ACT_MENU, 0);
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn paint(hwnd: HWND) {
    FLOAT.with(|f| {
        let borrow = f.borrow();
        let Some(st) = borrow.as_ref() else {
            return;
        };
        unsafe {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            if hdc.is_null() {
                return;
            }
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut rc);
            let bg = if !st.enabled {
                BG_OFF
            } else if st.chinese {
                BG_ZH
            } else {
                BG_EN
            };
            let brush = CreateSolidBrush(bg);
            FillRect(hdc, &rc, brush);
            DeleteObject(brush as HGDIOBJ);

            let old_font = SelectObject(hdc, st.font as HGDIOBJ);
            SetBkMode(hdc, TRANSPARENT as i32);
            SetTextColor(hdc, 0x00FFFFFF);
            let glyph = if !st.enabled {
                "停"
            } else if st.chinese {
                "中"
            } else {
                "英"
            };
            let g = wide(glyph);
            let mut trc = rc;
            DrawTextW(
                hdc,
                g.as_ptr(),
                -1,
                &mut trc,
                DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_NOPREFIX,
            );
            SelectObject(hdc, old_font);

            let border = CreateSolidBrush(BORDER);
            FrameRect(hdc, &rc, border);
            DeleteObject(border as HGDIOBJ);
            EndPaint(hwnd, &ps);
        }
    });
}

/// 创建悬浮状态图标，默认停靠在主显示器右下角（任务栏上方）。
pub fn create(host: HWND, chinese: bool, enabled: bool) -> bool {
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let cls = wide(CLASS_NAME);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(float_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_SIZEALL),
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
            wide("YzimeStatus").as_ptr(),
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
        let w = mul_div(46, dpi as i32, 96).max(32);
        let h = mul_div(30, dpi as i32, 96).max(22);
        let face = wide("Microsoft YaHei UI");
        let font = CreateFontW(
            -mul_div(16, dpi as i32, 96),
            0,
            0,
            0,
            FW_BOLD as i32,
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
            DestroyWindow(hwnd);
            return false;
        }
        let (mut x, mut y) = (0, 0);
        if let Some((left, top, right, bottom)) = work_area(0, 0) {
            let margin = mul_div(18, dpi as i32, 96);
            x = right - w - margin;
            y = bottom - h - margin;
            let _ = (left, top);
        }
        FLOAT.with(|f| {
            *f.borrow_mut() = Some(FloatState {
                hwnd,
                host,
                font,
                chinese,
                enabled,
                dragging: false,
                moved: false,
                start_cursor: (0, 0),
                start_win: (0, 0),
            });
        });
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            x,
            y,
            w,
            h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        InvalidateRect(hwnd, std::ptr::null(), 0);
        true
    }
}

/// 状态变化后刷新悬浮图标显示。
pub fn update(chinese: bool, enabled: bool) {
    // 先在闭包内更新状态并释放借用，再触发重绘；
    // UpdateWindow 会同步回调 WM_PAINT，若仍持有可变借用会导致重入冲突。
    let hwnd = FLOAT.with(|f| -> Option<HWND> {
        let mut borrow = f.borrow_mut();
        let st = borrow.as_mut()?;
        if st.chinese == chinese && st.enabled == enabled {
            return None;
        }
        st.chinese = chinese;
        st.enabled = enabled;
        Some(st.hwnd)
    });
    if let Some(hwnd) = hwnd {
        unsafe {
            InvalidateRect(hwnd, std::ptr::null(), 0);
            UpdateWindow(hwnd);
        }
    }
}

pub fn destroy() {
    FLOAT.with(|f| {
        if let Some(st) = f.borrow_mut().take() {
            unsafe {
                if !st.hwnd.is_null() {
                    DestroyWindow(st.hwnd);
                }
                if !st.font.is_null() {
                    DeleteObject(st.font as HGDIOBJ);
                }
            }
        }
    });
}
