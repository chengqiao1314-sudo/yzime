//! 常用设置面板：原生 Win32 控件（ComboBox / Edit / CheckBox），保存后写回 `Data/Yzime.ini` 并热重载。

use std::cell::RefCell;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::config::Config;
use crate::view::{wide, work_area};

const CLASS_NAME: &str = "YzimeNativeSettings";

const ID_COMBO: i32 = 101;
const ID_FONT: i32 = 102;
const ID_SIZE: i32 = 103;
const ID_PAGE: i32 = 104;
const ID_CHK_BASE: i32 = 110;
const ID_SAVE: i32 = 201;
const ID_CANCEL: i32 = 202;
const ID_LEXICON: i32 = 203;
const ID_SKIN: i32 = 204;

const CHECK_LABELS: [&str; 12] = [
    "简繁转换",
    "辅助码",
    "模糊音",
    "自学习（组词记忆）",
    "动态调频",
    "重码词降频",
    "字频固定（单字不调频）",
    "一次到顶",
    "显示悬浮状态图标",
    "显示系统托盘图标",
    "形码四码上屏",
    "形码 z 引导拼音",
];

/// 设置面板提交的表单数据（由主程序合并进当前 `Config` 并热重载）。
pub struct SettingsForm {
    /// 对应 `config::SCHEME_CHOICES` 下标
    pub scheme_idx: usize,
    pub font_name: String,
    pub font_size: i32,
    pub page_size: usize,
    pub traditional: bool,
    pub fuzhuma: bool,
    pub fuzzy: bool,
    pub learning: bool,
    pub wordfrequency: bool,
    pub decfre: bool,
    pub fixedword: bool,
    pub tofirst: bool,
    pub show_float: bool,
    pub show_tray: bool,
    pub four_code_commit: bool,
    pub z_guide_pinyin: bool,
}

struct SettingsWin {
    hwnd: HWND,
    font: HFONT,
}

thread_local! {
    static SETTINGS: RefCell<Option<SettingsWin>> = const { RefCell::new(None) };
}

fn mul_div(a: i32, b: i32, c: i32) -> i32 {
    ((a as i64 * b as i64 + (c as i64) / 2) / c as i64) as i32
}

/// 当前焦点是否在设置窗口内（在其内打字时钩子必须放行按键）。
pub fn owns_foreground() -> bool {
    let fg = unsafe { GetForegroundWindow() };
    if fg.is_null() {
        return false;
    }
    SETTINGS.with(|s| {
        s.borrow()
            .as_ref()
            .map(|w| fg == w.hwnd || unsafe { IsChild(w.hwnd, fg) != 0 })
            .unwrap_or(false)
    })
}

/// 打开设置窗口（已打开则前置）。
pub fn show(cfg: &Config) {
    let existing = SETTINGS.with(|s| s.borrow().as_ref().map(|w| w.hwnd));
    if let Some(hwnd) = existing {
        unsafe {
            ShowWindow(hwnd, SW_SHOWNORMAL);
            SetForegroundWindow(hwnd);
        }
        return;
    }
    unsafe {
        create(cfg);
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

unsafe fn create(cfg: &Config) {
    let hinst = GetModuleHandleW(std::ptr::null());
    let cls = wide(CLASS_NAME);
    let icon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(settings_proc),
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
        wide("影子输入法 - 设置").as_ptr(),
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

    let x_label = s(22);
    let x_ctrl = s(132);

    // 输入方案
    add_ctl(hwnd, "STATIC", "输入方案：", 0, 0, x_label, s(22), s(100), s(20), font);
    let combo = add_ctl(
        hwnd,
        "COMBOBOX",
        "",
        (CBS_DROPDOWNLIST as u32) | WS_VSCROLL | WS_TABSTOP,
        ID_COMBO,
        x_ctrl,
        s(18),
        s(240),
        s(200),
        font,
    );
    let current_key = cfg.scheme_key();
    let mut scheme_idx = 0usize;
    for (i, (_, label, _)) in crate::config::SCHEME_CHOICES.iter().enumerate() {
        let w = wide(label);
        SendMessageW(combo, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
        if crate::config::SCHEME_CHOICES[i].0 == current_key {
            scheme_idx = i;
        }
    }
    SendMessageW(combo, CB_SETCURSEL, scheme_idx, 0);

    // 候选字体
    add_ctl(hwnd, "STATIC", "候选字体：", 0, 0, x_label, s(62), s(100), s(20), font);
    let edit_font = add_ctl(
        hwnd,
        "EDIT",
        "",
        (ES_AUTOHSCROLL as u32) | WS_BORDER | WS_TABSTOP,
        ID_FONT,
        x_ctrl,
        s(56),
        s(240),
        s(24),
        font,
    );
    let font_w = wide(&cfg.font_name);
    SetWindowTextW(edit_font, font_w.as_ptr());

    // 候选字号
    add_ctl(hwnd, "STATIC", "候选字号：", 0, 0, x_label, s(98), s(100), s(20), font);
    let edit_size = add_ctl(
        hwnd,
        "EDIT",
        "",
        (ES_AUTOHSCROLL as u32) | WS_BORDER | WS_TABSTOP,
        ID_SIZE,
        x_ctrl,
        s(92),
        s(64),
        s(24),
        font,
    );
    let size_w = wide(&cfg.font_size.to_string());
    SetWindowTextW(edit_size, size_w.as_ptr());
    add_ctl(hwnd, "STATIC", "（10 - 48）", 0, 0, x_ctrl + s(76), s(98), s(160), s(20), font);

    // 每页候选数
    add_ctl(hwnd, "STATIC", "每页候选数：", 0, 0, x_label, s(134), s(100), s(20), font);
    let edit_page = add_ctl(
        hwnd,
        "EDIT",
        "",
        (ES_AUTOHSCROLL as u32) | WS_BORDER | WS_TABSTOP,
        ID_PAGE,
        x_ctrl,
        s(128),
        s(64),
        s(24),
        font,
    );
    let page_w = wide(&cfg.page_size.to_string());
    SetWindowTextW(edit_page, page_w.as_ptr());
    add_ctl(hwnd, "STATIC", "（1 - 9）", 0, 0, x_ctrl + s(76), s(134), s(160), s(20), font);

    // 功能开关（两列）
    let checks = [
        cfg.traditional,
        cfg.fuzhuma,
        cfg.fuzzy.any(),
        cfg.learning,
        cfg.wordfrequency,
        cfg.decfre,
        cfg.fixedword,
        cfg.tofirst,
        cfg.show_float,
        cfg.show_tray,
        cfg.four_code_commit,
        cfg.z_guide_pinyin,
    ];
    for (i, label) in CHECK_LABELS.iter().enumerate() {
        let col = i / 6;
        let row = i % 6;
        let x = if col == 0 { s(24) } else { s(240) };
        let y = s(172 + row as i32 * 30);
        let h = add_ctl(
            hwnd,
            "BUTTON",
            label,
            (BS_AUTOCHECKBOX as u32) | WS_TABSTOP,
            ID_CHK_BASE + i as i32,
            x,
            y,
            s(210),
            s(24),
            font,
        );
        if checks[i] {
            SendMessageW(h, BM_SETCHECK, 1, 0);
        }
    }

    // 按钮与说明
    add_ctl(
        hwnd,
        "BUTTON",
        "保存",
        (BS_DEFPUSHBUTTON as u32) | WS_TABSTOP,
        ID_SAVE,
        s(38),
        s(364),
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
        s(130),
        s(364),
        s(84),
        s(28),
        font,
    );
    add_ctl(
        hwnd,
        "BUTTON",
        "外观…",
        (BS_PUSHBUTTON as u32) | WS_TABSTOP,
        ID_SKIN,
        s(222),
        s(364),
        s(84),
        s(28),
        font,
    );
    add_ctl(
        hwnd,
        "BUTTON",
        "词库管理…",
        (BS_PUSHBUTTON as u32) | WS_TABSTOP,
        ID_LEXICON,
        s(314),
        s(364),
        s(108),
        s(28),
        font,
    );
    add_ctl(
        hwnd,
        "STATIC",
        "保存后立即生效：字体、字号、输入方案与各开关无需重启。",
        0,
        0,
        s(24),
        s(404),
        s(414),
        s(20),
        font,
    );

    SETTINGS.with(|st| {
        *st.borrow_mut() = Some(SettingsWin { hwnd, font });
    });

    let mut rc = RECT {
        left: 0,
        top: 0,
        right: s(460),
        bottom: s(436),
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

unsafe fn get_text(hwnd: HWND) -> String {
    if hwnd.is_null() {
        return String::new();
    }
    let mut buf = vec![0u16; 512];
    let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..len.max(0) as usize])
}

unsafe fn is_checked(hwnd: HWND, id: i32) -> bool {
    SendMessageW(GetDlgItem(hwnd, id), BM_GETCHECK, 0, 0) != 0
}

unsafe fn error_box(hwnd: HWND, msg: &str) {
    MessageBoxW(
        hwnd,
        wide(msg).as_ptr(),
        wide("影子输入法 - 设置").as_ptr(),
        MB_OK | MB_ICONWARNING,
    );
}

unsafe fn on_save(hwnd: HWND) {
    let scheme_idx = SendMessageW(GetDlgItem(hwnd, ID_COMBO), CB_GETCURSEL, 0, 0);
    let scheme_idx = if scheme_idx < 0 { 0 } else { scheme_idx as usize };
    let mut font_name = get_text(GetDlgItem(hwnd, ID_FONT)).trim().to_string();
    if font_name.is_empty() {
        font_name = "Microsoft YaHei UI".to_string();
    }
    let size_txt = get_text(GetDlgItem(hwnd, ID_SIZE));
    let Ok(font_size) = size_txt.trim().parse::<i32>() else {
        error_box(hwnd, "候选字号需为 10 - 48 的整数。");
        return;
    };
    if !(10..=48).contains(&font_size) {
        error_box(hwnd, "候选字号需为 10 - 48 的整数。");
        return;
    }
    let page_txt = get_text(GetDlgItem(hwnd, ID_PAGE));
    let Ok(page_size) = page_txt.trim().parse::<usize>() else {
        error_box(hwnd, "每页候选数需为 1 - 9 的整数。");
        return;
    };
    if !(1..=9).contains(&page_size) {
        error_box(hwnd, "每页候选数需为 1 - 9 的整数。");
        return;
    }
    let form = SettingsForm {
        scheme_idx,
        font_name,
        font_size,
        page_size,
        traditional: is_checked(hwnd, ID_CHK_BASE),
        fuzhuma: is_checked(hwnd, ID_CHK_BASE + 1),
        fuzzy: is_checked(hwnd, ID_CHK_BASE + 2),
        learning: is_checked(hwnd, ID_CHK_BASE + 3),
        wordfrequency: is_checked(hwnd, ID_CHK_BASE + 4),
        decfre: is_checked(hwnd, ID_CHK_BASE + 5),
        fixedword: is_checked(hwnd, ID_CHK_BASE + 6),
        tofirst: is_checked(hwnd, ID_CHK_BASE + 7),
        show_float: is_checked(hwnd, ID_CHK_BASE + 8),
        show_tray: is_checked(hwnd, ID_CHK_BASE + 9),
        four_code_commit: is_checked(hwnd, ID_CHK_BASE + 10),
        z_guide_pinyin: is_checked(hwnd, ID_CHK_BASE + 11),
    };
    match crate::apply_settings(form) {
        Ok(()) => {
            DestroyWindow(hwnd);
        }
        Err(msg) => error_box(hwnd, &msg),
    }
}

unsafe extern "system" fn settings_proc(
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
                if id == ID_LEXICON {
                    crate::lexicon::show();
                    return 0;
                }
                if id == ID_SKIN {
                    crate::skin::show();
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
            SETTINGS.with(|st| {
                if let Some(sw) = st.borrow_mut().take() {
                    if !sw.font.is_null() {
                        DeleteObject(sw.font as HGDIOBJ);
                    }
                }
            });
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
