//! 系统托盘图标：显示当前状态（中/英/停用），左键切换中英，右键菜单切换与退出。

use std::sync::atomic::{AtomicIsize, Ordering};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// 托盘回调消息（lparam 为鼠标消息）
pub const WM_TRAY: u32 = WM_APP + 2;
const TRAY_ID: u32 = 1;

const CMD_ZH: usize = 1;
const CMD_EN: usize = 2;
const CMD_TOGGLE_ENABLE: usize = 3;
const CMD_SETTINGS: usize = 4;
const CMD_QUIT: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    Chinese,
    English,
    ToggleEnabled,
    Settings,
    Quit,
}

static ICON: AtomicIsize = AtomicIsize::new(0);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn copy_wide(dst: &mut [u16], s: &str) {
    let w = wide(s);
    let n = w.len().min(dst.len());
    dst[..n].copy_from_slice(&w[..n]);
    if n < dst.len() {
        dst[n] = 0;
    }
}

fn tip_text(chinese: bool, enabled: bool) -> String {
    if !enabled {
        "影子输入法 · 已停用（Ctrl+Alt+F12 启用）".to_string()
    } else if chinese {
        "影子输入法 · 中文输入（左键切换中/英）".to_string()
    } else {
        "影子输入法 · 英文输入（左键切换中/英）".to_string()
    }
}

/// 动态绘制 32x32 状态图标：绿=中文、蓝=英文、灰=停用。
fn make_icon(chinese: bool, enabled: bool) -> HICON {
    unsafe {
        let size = 32i32;
        let (bg, glyph) = if !enabled {
            (0x006E6E6Eu32, "停")
        } else if chinese {
            (0x00589A2Eu32, "中")
        } else {
            (0x00C87834u32, "英")
        };
        let screen = GetDC(std::ptr::null_mut());
        let color_bmp = CreateCompatibleBitmap(screen, size, size);
        let mem = CreateCompatibleDC(screen);
        let old_bmp = SelectObject(mem, color_bmp as HGDIOBJ);
        let rc = RECT {
            left: 0,
            top: 0,
            right: size,
            bottom: size,
        };
        let brush = CreateSolidBrush(bg);
        FillRect(mem, &rc, brush);
        DeleteObject(brush as HGDIOBJ);

        let face = wide("Microsoft YaHei UI");
        let font = CreateFontW(
            -22,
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
        let old_font = SelectObject(mem, font as HGDIOBJ);
        SetBkMode(mem, TRANSPARENT as i32);
        SetTextColor(mem, 0x00FFFFFF);
        let g = wide(glyph);
        let mut trc = rc;
        DrawTextW(
            mem,
            g.as_ptr(),
            -1,
            &mut trc,
            DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_NOPREFIX,
        );
        SelectObject(mem, old_font);
        DeleteObject(font as HGDIOBJ);
        SelectObject(mem, old_bmp);
        DeleteDC(mem);
        ReleaseDC(std::ptr::null_mut(), screen);

        // 掩码全 0：整个图标不透明
        let mask_bits = [0u8; 32 * 4];
        let mask_bmp = CreateBitmap(size, size, 1, 1, mask_bits.as_ptr() as *const _);
        let ii = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let icon = CreateIconIndirect(&ii);
        DeleteObject(mask_bmp as HGDIOBJ);
        DeleteObject(color_bmp as HGDIOBJ);
        icon
    }
}

fn notify_data(hwnd: HWND, flags: NOTIFY_ICON_DATA_FLAGS) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ID;
    nid.uFlags = flags;
    nid.uCallbackMessage = WM_TRAY;
    nid
}

/// 添加托盘图标并弹出一次启动提示。
pub fn add(hwnd: HWND, chinese: bool, enabled: bool) {
    unsafe {
        let icon = make_icon(chinese, enabled);
        ICON.store(icon as isize, Ordering::Relaxed);
        let mut nid = notify_data(hwnd, NIF_ICON | NIF_TIP | NIF_MESSAGE);
        nid.hIcon = icon;
        copy_wide(&mut nid.szTip, &tip_text(chinese, enabled));
        Shell_NotifyIconW(NIM_ADD, &nid);

        // 启动气泡：告知已运行以及切换/退出方式
        let mut info = notify_data(hwnd, NIF_INFO);
        copy_wide(&mut info.szInfoTitle, "影子输入法已启动");
        copy_wide(
            &mut info.szInfo,
            "桌面右下角悬浮图标或托盘图标：左键切换中/英，右键菜单可停用或退出。",
        );
        info.dwInfoFlags = NIIF_INFO;
        info.Anonymous.uTimeout = 4000;
        Shell_NotifyIconW(NIM_MODIFY, &info);
    }
}

/// 状态变化后刷新图标与提示文字。
pub fn update(hwnd: HWND, chinese: bool, enabled: bool) {
    unsafe {
        let icon = make_icon(chinese, enabled);
        let old = ICON.swap(icon as isize, Ordering::Relaxed) as HICON;
        if !old.is_null() {
            DestroyIcon(old);
        }
        let mut nid = notify_data(hwnd, NIF_ICON | NIF_TIP | NIF_MESSAGE);
        nid.hIcon = icon;
        copy_wide(&mut nid.szTip, &tip_text(chinese, enabled));
        Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

pub fn remove(hwnd: HWND) {
    unsafe {
        let nid = notify_data(hwnd, 0);
        Shell_NotifyIconW(NIM_DELETE, &nid);
        let old = ICON.swap(0, Ordering::Relaxed) as HICON;
        if !old.is_null() {
            DestroyIcon(old);
        }
    }
}

/// 在鼠标位置弹出右键菜单，返回用户选择的命令。
pub fn show_menu(hwnd: HWND, chinese: bool, enabled: bool) -> Option<TrayCommand> {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return None;
        }
        let zh = wide("中文输入");
        let en = wide("英文输入");
        let zh_flags = MF_STRING | if enabled && chinese { MF_CHECKED } else { 0 };
        let en_flags = MF_STRING | if enabled && !chinese { MF_CHECKED } else { 0 };
        AppendMenuW(menu, zh_flags, CMD_ZH, zh.as_ptr());
        AppendMenuW(menu, en_flags, CMD_EN, en.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        let toggle_text = wide(if enabled { "停用输入法" } else { "启用输入法" });
        AppendMenuW(menu, MF_STRING, CMD_TOGGLE_ENABLE, toggle_text.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        let settings = wide("设置…");
        AppendMenuW(menu, MF_STRING, CMD_SETTINGS, settings.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        let quit = wide("退出");
        AppendMenuW(menu, MF_STRING, CMD_QUIT, quit.as_ptr());

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        match cmd as usize {
            CMD_ZH => Some(TrayCommand::Chinese),
            CMD_EN => Some(TrayCommand::English),
            CMD_TOGGLE_ENABLE => Some(TrayCommand::ToggleEnabled),
            CMD_SETTINGS => Some(TrayCommand::Settings),
            CMD_QUIT => Some(TrayCommand::Quit),
            _ => None,
        }
    }
}
