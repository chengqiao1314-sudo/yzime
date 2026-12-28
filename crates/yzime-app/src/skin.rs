//! 外观/皮肤设置窗口：候选窗留白、边框、配色。

use std::cell::RefCell;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::config::{format_color, Config};
use crate::view::{wide, work_area};

const CLASS_NAME: &str = "YzimeNativeSkin";

const ID_PAD_X: i32 = 401;
const ID_PAD_Y: i32 = 402;
const ID_GAP: i32 = 403;
const ID_ITEM_PAD_X: i32 = 404;
const ID_ROW_PAD_Y: i32 = 405;
const ID_ROW_GAP: i32 = 406;
const ID_BORDER_W: i32 = 407;
const ID_COLOR_BASE: i32 = 411;
const ID_SAVE: i32 = 421;
const ID_CANCEL: i32 = 422;

const COLOR_LABELS: [&str; 6] = [
    "背景色",
    "文字色",
    "高亮背景色",
    "高亮文字色",
    "编码颜色",
    "边框颜色",
];

struct SkinWin {
    hwnd: HWND,
    font: HFONT,
    /// 0 背景色 1 文字色 2 高亮背景色 3 高亮文字色 4 编码颜色 5 边框颜色
    colors: [u32; 6],
    cust_colors: [u32; 16],
}

thread_local! {
    static SKIN: RefCell<Option<SkinWin>> = const { RefCell::new(None) };
}

fn mul_div(a: i32, b: i32, c: i32) -> i32 {
    ((a as i64 * b as i64 + (c as i64) / 2) / c as i64) as i32
}

/// 当前焦点是否在外观设置窗口内（在其内打字时钩子必须放行按键）。
pub fn owns_foreground() -> bool {
    let fg = unsafe { GetForegroundWindow() };
    if fg.is_null() {
        return false;
    }
    SKIN.with(|s| {
        s.borrow()
            .as_ref()
            .map(|w| fg == w.hwnd || unsafe { IsChild(w.hwnd, fg) != 0 })
            .unwrap_or(false)
    })
}

/// 打开外观设置窗口（已打开则前置）。
pub fn show() {
    let existing = SKIN.with(|s| s.borrow().as_ref().map(|w| w.hwnd));
    if let Some(hwnd) = existing {
        unsafe {
            ShowWindow(hwnd, SW_SHOWNORMAL);
            SetForegroundWindow(hwnd);
        }
        return;
    }
    let Some(cfg) = crate::current_config() else {
        return;
    };
    unsafe {
        create(&cfg);
    }
}

unsafe fn add_ctl(
    parent: HWND,
    class: &str,
    text: &str,
    style: u32,
    id: i32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    font: HFONT,
) -> HWND {
    let cls = wide(class);
    let txt = wide(text);
    let hwnd = CreateWindowExW(
        0,
        cls.as_ptr(),
        txt.as_ptr(),
        WS_CHILD | WS_VISIBLE | style,
        x,
        y,
        w,
        h,
        parent,
        (id as usize) as HMENU,
        GetModuleHandleW(std::ptr::null()),
        std::ptr::null(),
    );
    if !hwnd.is_null() && !font.is_null() {
        SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
    }
    hwnd
}

unsafe fn set_edit_num(hwnd: HWND, id: i32, v: i32) {
    let h = GetDlgItem(hwnd, id);
    if !h.is_null() {
        SetWindowTextW(h, wide(&v.to_string()).as_ptr());
    }
}

unsafe fn create(cfg: &Config) {
    let hinst = GetModuleHandleW(std::ptr::null());
    let cls = wide(CLASS_NAME);
    let icon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(skin_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: icon,
        hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
        hbrBackground: (COLOR_BTNFACE + 1) as usize as HBRUSH,
        lpszMenuName: std::ptr::null(),
        lpszClassName: cls.as_ptr(),
        hIconSm: icon,
    };
    let atom = RegisterClassExW(&wc);
    if atom == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
        return;
    }
    let style = WS_CAPTION | WS_SYSMENU;
    let hwnd = CreateWindowExW(
        WS_EX_APPWINDOW,
        cls.as_ptr(),
        wide("影子输入法 - 外观").as_ptr(),
        style,
        0,
        0,
        100,
        100,
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        hinst,
        std::ptr::null(),
    );
    if hwnd.is_null() {
        return;
    }
    let dpi = GetDpiForWindow(hwnd).max(96);
    let s = |v: i32| mul_div(v, dpi as i32, 96);
    let face = wide("Microsoft YaHei UI");
    let font = CreateFontW(
        -s(14),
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

    let edit_style = (ES_AUTOHSCROLL as u32) | WS_BORDER | WS_TABSTOP;
    let label = |text: &str, x: i32, y: i32, w: i32, font: HFONT| -> HWND {
        add_ctl(hwnd, "STATIC", text, 0, 0, x, y, w, s(20), font)
    };

    // 第一行：水平/垂直内边距、候选间距
    label("水平内边距", s(20), s(22), s(86), font);
    add_ctl(hwnd, "EDIT", "", edit_style, ID_PAD_X, s(108), s(18), s(52), s(22), font);
    set_edit_num(hwnd, ID_PAD_X, cfg.pad_x);

    label("垂直内边距", s(172), s(22), s(86), font);
    add_ctl(hwnd, "EDIT", "", edit_style, ID_PAD_Y, s(260), s(18), s(52), s(22), font);
    set_edit_num(hwnd, ID_PAD_Y, cfg.pad_y);

    label("候选间距", s(322), s(22), s(64), font);
    add_ctl(hwnd, "EDIT", "", edit_style, ID_GAP, s(388), s(18), s(52), s(22), font);
    set_edit_num(hwnd, ID_GAP, cfg.gap);

    // 第二行：高亮内边距、行内留白、行间距
    label("高亮内边距", s(20), s(56), s(86), font);
    add_ctl(hwnd, "EDIT", "", edit_style, ID_ITEM_PAD_X, s(108), s(52), s(52), s(22), font);
    set_edit_num(hwnd, ID_ITEM_PAD_X, cfg.item_pad_x);

    label("行内留白", s(172), s(56), s(86), font);
    add_ctl(hwnd, "EDIT", "", edit_style, ID_ROW_PAD_Y, s(260), s(52), s(52), s(22), font);
    set_edit_num(hwnd, ID_ROW_PAD_Y, cfg.row_pad_y);

    label("行间距", s(322), s(56), s(64), font);
    add_ctl(hwnd, "EDIT", "", edit_style, ID_ROW_GAP, s(388), s(52), s(52), s(22), font);
    set_edit_num(hwnd, ID_ROW_GAP, cfg.row_gap);

    // 第三行：边框宽度
    label("边框宽度", s(20), s(90), s(86), font);
    add_ctl(hwnd, "EDIT", "", edit_style, ID_BORDER_W, s(108), s(86), s(52), s(22), font);
    set_edit_num(hwnd, ID_BORDER_W, cfg.border_width);
    add_ctl(hwnd, "STATIC", "（0 - 6，0 为无边框）", 0, 0, s(168), s(90), s(200), s(20), font);

    // 颜色按钮（两列三行）
    let colors = [
        cfg.bg,
        cfg.text,
        cfg.focus_bg,
        cfg.focus_text,
        cfg.code_color,
        cfg.border,
    ];
    for (i, name) in COLOR_LABELS.iter().enumerate() {
        let col = i % 2;
        let row = i / 2;
        let x = if col == 0 { s(20) } else { s(240) };
        let y = s(126 + row as i32 * 36);
        let text = format!("{}：#{}…", name, format_color(colors[i]));
        add_ctl(
            hwnd,
            "BUTTON",
            &text,
            (BS_PUSHBUTTON as u32) | WS_TABSTOP,
            ID_COLOR_BASE + i as i32,
            x,
            y,
            s(205),
            s(28),
            font,
        );
    }

    add_ctl(
        hwnd,
        "STATIC",
        "留白与边框单位为逻辑像素（随系统缩放自动换算）；保存后立即重建候选窗。\n\
         若觉得框偏大，可把内边距调为 12 / 10、候选间距 14、行内留白 4、行间距 6。",
        0,
        0,
        s(20),
        s(240),
        s(430),
        s(38),
        font,
    );

    add_ctl(
        hwnd,
        "BUTTON",
        "保存",
        (BS_DEFPUSHBUTTON as u32) | WS_TABSTOP,
        ID_SAVE,
        s(270),
        s(284),
        s(84),
        s(28),
        font,
    );
    add_ctl(
        hwnd,
        "BUTTON",
        "取消",
        (BS_PUSHBUTTON as u32) | WS_TABSTOP,
        ID_CANCEL,
        s(364),
        s(284),
        s(84),
        s(28),
        font,
    );

    SKIN.with(|st| {
        *st.borrow_mut() = Some(SkinWin {
            hwnd,
            font,
            colors,
            cust_colors: [0x00FF_FFFF; 16],
        });
    });

    let mut rc = RECT {
        left: 0,
        top: 0,
        right: s(470),
        bottom: s(330),
    };
    AdjustWindowRectEx(&mut rc, style, 0, 0);
    let ww = rc.right - rc.left;
    let wh = rc.bottom - rc.top;
    let (mut x, mut y) = (0, 0);
    if let Some((left, top, right, bottom)) = work_area(0, 0) {
        x = left + ((right - left) - ww) / 2;
        y = top + ((bottom - top) - wh) / 2;
    }
    SetWindowPos(hwnd, HWND_TOP, x, y, ww, wh, SWP_NOACTIVATE);
    ShowWindow(hwnd, SW_SHOW);
    SetForegroundWindow(hwnd);
}

unsafe fn get_text(hwnd: HWND, id: i32) -> String {
    let h = GetDlgItem(hwnd, id);
    if h.is_null() {
        return String::new();
    }
    let mut buf = vec![0u16; 256];
    let len = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..len.max(0) as usize])
}

unsafe fn error_box(hwnd: HWND, msg: &str) {
    MessageBoxW(
        hwnd,
        wide(msg).as_ptr(),
        wide("影子输入法 - 外观").as_ptr(),
        MB_OK | MB_ICONWARNING,
    );
}

unsafe fn parse_num(hwnd: HWND, id: i32, name: &str, min: i32, max: i32) -> Option<i32> {
    match get_text(hwnd, id).trim().parse::<i32>() {
        Ok(v) if (min..=max).contains(&v) => Some(v),
        _ => {
            error_box(
                hwnd,
                &format!("{name}需为 {min} - {max} 的整数。"),
            );
            None
        }
    }
}

unsafe fn pick_color(hwnd: HWND, idx: usize) {
    let (initial, mut cust) = SKIN.with(|s| {
        s.borrow()
            .as_ref()
            .map(|w| (w.colors[idx], w.cust_colors))
            .unwrap_or((0, [0u32; 16]))
    });
    let mut cc: CHOOSECOLORW = std::mem::zeroed();
    cc.lStructSize = std::mem::size_of::<CHOOSECOLORW>() as u32;
    cc.hwndOwner = hwnd;
    cc.rgbResult = initial;
    cc.lpCustColors = cust.as_mut_ptr();
    cc.Flags = CC_RGBINIT | CC_FULLOPEN | CC_ANYCOLOR;
    if ChooseColorW(&mut cc) == 0 {
        return;
    }
    let chosen = cc.rgbResult;
    SKIN.with(|s| {
        if let Some(w) = s.borrow_mut().as_mut() {
            w.colors[idx] = chosen;
            w.cust_colors = cust;
        }
    });
    let text = format!("{}：#{}…", COLOR_LABELS[idx], format_color(chosen));
    let btn = GetDlgItem(hwnd, ID_COLOR_BASE + idx as i32);
    if !btn.is_null() {
        SetWindowTextW(btn, wide(&text).as_ptr());
    }
}

unsafe fn on_save(hwnd: HWND) {
    let Some(pad_x) = parse_num(hwnd, ID_PAD_X, "水平内边距", 0, 60) else {
        return;
    };
    let Some(pad_y) = parse_num(hwnd, ID_PAD_Y, "垂直内边距", 0, 60) else {
        return;
    };
    let Some(gap) = parse_num(hwnd, ID_GAP, "候选间距", 0, 60) else {
        return;
    };
    let Some(item_pad_x) = parse_num(hwnd, ID_ITEM_PAD_X, "高亮内边距", 0, 30) else {
        return;
    };
    let Some(row_pad_y) = parse_num(hwnd, ID_ROW_PAD_Y, "行内留白", 0, 40) else {
        return;
    };
    let Some(row_gap) = parse_num(hwnd, ID_ROW_GAP, "行间距", 0, 40) else {
        return;
    };
    let Some(border_width) = parse_num(hwnd, ID_BORDER_W, "边框宽度", 0, 6) else {
        return;
    };
    let colors = SKIN.with(|s| s.borrow().as_ref().map(|w| w.colors));
    let Some(colors) = colors else {
        return;
    };
    let Some(mut cfg) = crate::current_config() else {
        return;
    };
    cfg.pad_x = pad_x;
    cfg.pad_y = pad_y;
    cfg.gap = gap;
    cfg.item_pad_x = item_pad_x;
    cfg.row_pad_y = row_pad_y;
    cfg.row_gap = row_gap;
    cfg.border_width = border_width;
    cfg.bg = colors[0];
    cfg.text = colors[1];
    cfg.focus_bg = colors[2];
    cfg.focus_text = colors[3];
    cfg.code_color = colors[4];
    cfg.border = colors[5];
    match crate::apply_config(cfg) {
        Ok(()) => {
            DestroyWindow(hwnd);
        }
        Err(msg) => error_box(hwnd, &msg),
    }
}

unsafe extern "system" fn skin_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as i32;
            let code = ((wparam >> 16) & 0xFFFF) as u32;
            if code == BN_CLICKED {
                if id == ID_SAVE {
                    on_save(hwnd);
                    return 0;
                }
                if id == ID_CANCEL {
                    DestroyWindow(hwnd);
                    return 0;
                }
                if (ID_COLOR_BASE..ID_COLOR_BASE + 6).contains(&id) {
                    pick_color(hwnd, (id - ID_COLOR_BASE) as usize);
                    return 0;
                }
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            SKIN.with(|st| {
                if let Some(w) = st.borrow_mut().take() {
                    if !w.font.is_null() {
                        DeleteObject(w.font as HGDIOBJ);
                    }
                }
            });
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
