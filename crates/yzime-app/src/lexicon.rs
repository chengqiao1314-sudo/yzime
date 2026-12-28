//! 词库管理窗口：查看/删除用户层条目，导入文本/TSV 与影子 ciku.db，整理与导出。

use std::cell::RefCell;
use std::path::PathBuf;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::view::{wide, work_area};
use yzime_core::UserEntry;

/// 列表最多显示的条目数（避免超大用户层拖慢窗口）。
pub const MAX_LIST: usize = 2000;

const CLASS_NAME: &str = "YzimeNativeLexicon";

const ID_STATS: i32 = 300;
const ID_LIST: i32 = 301;
const ID_TABLE: i32 = 302;
const ID_DEFAULT_WEIGHT: i32 = 303;
const ID_MIN_WEIGHT: i32 = 304;
const ID_SEARCH: i32 = 305;
const ID_IMPORT_TXT: i32 = 311;
const ID_IMPORT_DB: i32 = 312;
const ID_ORGANIZE: i32 = 313;
const ID_EXPORT: i32 = 314;
const ID_DELETE: i32 = 315;
const ID_CLEAR: i32 = 316;
const ID_RESULT: i32 = 317;
const ID_ADD: i32 = 318;
const ID_EDIT: i32 = 319;
const ID_UNDO: i32 = 320;

const WORD_CLASS: &str = "YzimeNativeWordEdit";
const ID_W_KEY: i32 = 331;
const ID_W_VALUE: i32 = 332;
const ID_W_WEIGHT: i32 = 333;
const ID_W_SAVE: i32 = 341;
const ID_W_CANCEL: i32 = 342;

pub struct LexiconSnapshot {
    pub user_path: PathBuf,
    pub total: usize,
    pub entries: Vec<UserEntry>,
}

struct LexiconWin {
    hwnd: HWND,
    font: HFONT,
    entries: Vec<UserEntry>,
    undo: Vec<Vec<UserEntry>>,
}

struct WordEditWin {
    hwnd: HWND,
    font: HFONT,
}

thread_local! {
    static LEXICON: RefCell<Option<LexiconWin>> = const { RefCell::new(None) };
    static WORD_EDIT: RefCell<Option<WordEditWin>> = const { RefCell::new(None) };
}

fn mul_div(a: i32, b: i32, c: i32) -> i32 {
    ((a as i64 * b as i64 + (c as i64) / 2) / c as i64) as i32
}

/// 当前焦点是否在词库管理窗口内（在其内打字时钩子必须放行按键）。
pub fn owns_foreground() -> bool {
    let fg = unsafe { GetForegroundWindow() };
    if fg.is_null() {
        return false;
    }
    let in_lexicon = LEXICON.with(|s| {
        s.borrow()
            .as_ref()
            .map(|w| fg == w.hwnd || unsafe { IsChild(w.hwnd, fg) != 0 })
            .unwrap_or(false)
    });
    if in_lexicon {
        return true;
    }
    WORD_EDIT.with(|s| {
        s.borrow()
            .as_ref()
            .map(|w| fg == w.hwnd || unsafe { IsChild(w.hwnd, fg) != 0 })
            .unwrap_or(false)
    })
}

/// 打开词库管理窗口（已打开则前置）。
pub fn show() {
    let existing = LEXICON.with(|s| s.borrow().as_ref().map(|w| w.hwnd));
    if let Some(hwnd) = existing {
        unsafe {
            ShowWindow(hwnd, SW_SHOWNORMAL);
            SetForegroundWindow(hwnd);
        }
        return;
    }
    unsafe {
        create();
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

unsafe fn create() {
    let hinst = GetModuleHandleW(std::ptr::null());
    let cls = wide(CLASS_NAME);
    let icon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(lexicon_proc),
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
        wide("影子输入法 - 词库管理").as_ptr(),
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

    add_ctl(
        hwnd,
        "STATIC",
        "用户词库：",
        0,
        ID_STATS,
        s(20),
        s(14),
        s(620),
        s(20),
        font,
    );

    add_ctl(hwnd, "STATIC", "影子表：", 0, 0, s(20), s(46), s(60), s(20), font);
    let combo = add_ctl(
        hwnd,
        "COMBOBOX",
        "",
        (CBS_DROPDOWNLIST as u32) | WS_VSCROLL | WS_TABSTOP,
        ID_TABLE,
        s(82),
        s(42),
        s(112),
        s(160),
        font,
    );
    for item in [
        "自动",
        "pinyin",
        "wubi98",
        "wubi86",
        "xiaohe",
        "郑码",
        "仓颉",
        "新世纪",
        "形意检字法",
        "现代五笔",
        "五笔画",
    ] {
        let w = wide(item);
        SendMessageW(combo, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
    }
    SendMessageW(combo, CB_SETCURSEL, 0, 0);

    add_ctl(hwnd, "STATIC", "导入默认权重：", 0, 0, s(208), s(46), s(96), s(20), font);
    let edit_def = add_ctl(
        hwnd,
        "EDIT",
        "",
        (ES_AUTOHSCROLL as u32) | WS_BORDER | WS_TABSTOP,
        ID_DEFAULT_WEIGHT,
        s(306),
        s(42),
        s(56),
        s(22),
        font,
    );
    SetWindowTextW(edit_def, wide("5000").as_ptr());

    add_ctl(hwnd, "STATIC", "整理最低权重：", 0, 0, s(374), s(46), s(96), s(20), font);
    let edit_min = add_ctl(
        hwnd,
        "EDIT",
        "",
        (ES_AUTOHSCROLL as u32) | WS_BORDER | WS_TABSTOP,
        ID_MIN_WEIGHT,
        s(472),
        s(42),
        s(56),
        s(22),
        font,
    );
    SetWindowTextW(edit_min, wide("0").as_ptr());

    // 查找行（支持 * / ? 通配）
    add_ctl(hwnd, "STATIC", "查找：", 0, 0, s(24), s(82), s(48), s(20), font);
    let edit_search = add_ctl(
        hwnd,
        "EDIT",
        "",
        (ES_AUTOHSCROLL as u32) | WS_BORDER | WS_TABSTOP,
        ID_SEARCH,
        s(72),
        s(78),
        s(220),
        s(22),
        font,
    );
    let _ = edit_search;
    add_ctl(
        hwnd,
        "STATIC",
        "支持 * ? 通配，留空显示全部",
        0,
        0,
        s(304),
        s(82),
        s(330),
        s(20),
        font,
    );

    let buttons: [(&str, i32, i32, i32, i32); 9] = [
        ("导入文本/TSV…", ID_IMPORT_TXT, 24, 108, 122),
        ("从 ciku.db 导入…", ID_IMPORT_DB, 156, 108, 136),
        ("整理…", ID_ORGANIZE, 302, 108, 64),
        ("导出文本…", ID_EXPORT, 376, 108, 92),
        ("删除选中", ID_DELETE, 478, 108, 78),
        ("清空词库", ID_CLEAR, 566, 108, 70),
        ("新建", ID_ADD, 24, 142, 62),
        ("编辑", ID_EDIT, 96, 142, 62),
        ("撤销", ID_UNDO, 168, 142, 62),
    ];
    for (label, id, x, y, w) in buttons {
        add_ctl(
            hwnd,
            "BUTTON",
            label,
            (BS_PUSHBUTTON as u32) | WS_TABSTOP,
            id,
            s(x),
            s(y),
            s(w),
            s(26),
            font,
        );
    }
    add_ctl(
        hwnd,
        "STATIC",
        "双击条目可编辑；写盘前自动备份为 user.yzu.bak。",
        0,
        0,
        s(240),
        s(146),
        s(396),
        s(20),
        font,
    );

    add_ctl(
        hwnd,
        "LISTBOX",
        "",
        (LBS_NOTIFY as u32) | WS_VSCROLL | WS_BORDER | WS_TABSTOP,
        ID_LIST,
        s(24),
        s(176),
        s(612),
        s(286),
        font,
    );

    add_ctl(hwnd, "STATIC", "", 0, ID_RESULT, s(24), s(472), s(612), s(38), font);

    LEXICON.with(|st| {
        *st.borrow_mut() = Some(LexiconWin {
            hwnd,
            font,
            entries: Vec::new(),
            undo: Vec::new(),
        });
    });
    refresh(hwnd);

    let mut rc = RECT {
        left: 0,
        top: 0,
        right: s(660),
        bottom: s(524),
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
    let mut buf = vec![0u16; 512];
    let len = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..len.max(0) as usize])
}

unsafe fn set_text(hwnd: HWND, id: i32, text: &str) {
    let h = GetDlgItem(hwnd, id);
    if !h.is_null() {
        SetWindowTextW(h, wide(text).as_ptr());
    }
}

unsafe fn parse_weight_edit(hwnd: HWND, id: i32, name: &str) -> Option<u32> {
    match get_text(hwnd, id).trim().parse::<u32>() {
        Ok(v) => Some(v),
        Err(_) => {
            error_box(hwnd, &format!("{name}需为非负整数。"));
            None
        }
    }
}

unsafe fn error_box(hwnd: HWND, msg: &str) {
    MessageBoxW(
        hwnd,
        wide(msg).as_ptr(),
        wide("词库管理").as_ptr(),
        MB_OK | MB_ICONWARNING,
    );
}

/// 通配匹配：`*`/`%` 匹配任意长度，`?`/`_` 匹配单字符；无通配符时按子串匹配。
fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let has_wild = p.iter().any(|c| matches!(c, '*' | '?' | '%' | '_'));
    if !has_wild {
        return t.windows(p.len().max(1)).any(|w| w == p.as_slice());
    }
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (usize::MAX, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == '_' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && (p[pi] == '*' || p[pi] == '%') {
            star = pi;
            mark = ti;
            pi += 1;
        } else if star != usize::MAX {
            pi = star + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && (p[pi] == '*' || p[pi] == '%') {
        pi += 1;
    }
    pi == p.len()
}

unsafe fn refresh(hwnd: HWND) {
    let Some(snap) = crate::lexicon_snapshot() else {
        return;
    };
    let pattern = get_text(hwnd, ID_SEARCH).trim().to_string();
    let entries: Vec<UserEntry> = if pattern.is_empty() {
        snap.entries
    } else {
        snap.entries
            .into_iter()
            .filter(|e| {
                wildcard_match(&pattern, &e.key) || wildcard_match(&pattern, &e.value)
            })
            .collect()
    };
    let lb = GetDlgItem(hwnd, ID_LIST);
    SendMessageW(lb, LB_RESETCONTENT, 0, 0);
    for e in &entries {
        let line = format!("{}    {}    ({})", e.key, e.value, e.weight);
        let w = wide(&line);
        SendMessageW(lb, LB_ADDSTRING, 0, w.as_ptr() as LPARAM);
    }
    let stats = if snap.total > entries.len() {
        format!(
            "用户词库：{}（共 {} 条，当前显示 {} 条）",
            snap.user_path.display(),
            snap.total,
            entries.len()
        )
    } else {
        format!(
            "用户词库：{}（共 {} 条）",
            snap.user_path.display(),
            snap.total
        )
    };
    set_text(hwnd, ID_STATS, &stats);
    LEXICON.with(|s| {
        if let Some(w) = s.borrow_mut().as_mut() {
            w.entries = entries;
        }
    });
}

/// 操作前保存撤销快照（最多保留最近 10 次）。
fn push_undo() {
    let snapshot = crate::lexicon_all_entries();
    LEXICON.with(|s| {
        if let Some(w) = s.borrow_mut().as_mut() {
            w.undo.push(snapshot);
            if w.undo.len() > 10 {
                w.undo.remove(0);
            }
        }
    });
}

fn wide_filter(filter: &str) -> Vec<u16> {
    filter.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn open_file_dialog(hwnd: HWND, title: &str, filter: &str) -> Option<PathBuf> {
    let mut buf = vec![0u16; 1024];
    let filter_w = wide_filter(filter);
    let title_w = wide(title);
    let mut ofn: OPENFILENAMEW = std::mem::zeroed();
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = hwnd;
    ofn.lpstrFilter = filter_w.as_ptr();
    ofn.lpstrFile = buf.as_mut_ptr();
    ofn.nMaxFile = buf.len() as u32;
    ofn.lpstrTitle = title_w.as_ptr();
    ofn.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    if GetOpenFileNameW(&mut ofn) == 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
}

unsafe fn save_file_dialog(
    hwnd: HWND,
    title: &str,
    filter: &str,
    default_name: &str,
    def_ext: &str,
) -> Option<PathBuf> {
    let mut buf = vec![0u16; 1024];
    let name_w = wide(default_name);
    let n = name_w.len().min(buf.len());
    buf[..n].copy_from_slice(&name_w[..n]);
    let filter_w = wide_filter(filter);
    let title_w = wide(title);
    let ext_w = wide(def_ext);
    let mut ofn: OPENFILENAMEW = std::mem::zeroed();
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = hwnd;
    ofn.lpstrFilter = filter_w.as_ptr();
    ofn.lpstrFile = buf.as_mut_ptr();
    ofn.nMaxFile = buf.len() as u32;
    ofn.lpstrTitle = title_w.as_ptr();
    ofn.lpstrDefExt = ext_w.as_ptr();
    ofn.Flags = OFN_EXPLORER | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    if GetSaveFileNameW(&mut ofn) == 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
}

unsafe fn import_text_flow(hwnd: HWND) {
    let Some(default_weight) = parse_weight_edit(hwnd, ID_DEFAULT_WEIGHT, "导入默认权重") else {
        return;
    };
    let Some(min_weight) = parse_weight_edit(hwnd, ID_MIN_WEIGHT, "整理最低权重") else {
        return;
    };
    let Some(path) = open_file_dialog(
        hwnd,
        "选择词库文本（UTF-8，TSV 或 key=value=weight）",
        "词库文本 (*.txt;*.tsv)\0*.txt;*.tsv\0所有文件 (*.*)\0*.*\0",
    ) else {
        return;
    };
    push_undo();
    match crate::lexicon_import_text(&path, default_weight, min_weight) {
        Ok(msg) => {
            set_text(hwnd, ID_RESULT, &msg);
            refresh(hwnd);
        }
        Err(e) => error_box(hwnd, &e),
    }
}

unsafe fn import_db_flow(hwnd: HWND) {
    let Some(min_weight) = parse_weight_edit(hwnd, ID_MIN_WEIGHT, "整理最低权重") else {
        return;
    };
    let table_idx = SendMessageW(GetDlgItem(hwnd, ID_TABLE), CB_GETCURSEL, 0, 0);
    let table = match table_idx {
        1 => Some("pinyin"),
        2 => Some("wubi98"),
        3 => Some("wubi86"),
        4 => Some("xiaohe"),
        5 => Some("郑码"),
        6 => Some("仓颉"),
        7 => Some("新世纪"),
        8 => Some("形意检字法"),
        9 => Some("现代五笔"),
        10 => Some("五笔画"),
        _ => None,
    };
    let Some(path) = open_file_dialog(
        hwnd,
        "选择影子词库数据库（ciku.db）",
        "SQLite 数据库 (*.db)\0*.db\0所有文件 (*.*)\0*.*\0",
    ) else {
        return;
    };
    push_undo();
    match crate::lexicon_import_db(&path, table, min_weight) {
        Ok(msg) => {
            set_text(hwnd, ID_RESULT, &msg);
            refresh(hwnd);
        }
        Err(e) => error_box(hwnd, &e),
    }
}

unsafe fn organize_flow(hwnd: HWND) {
    let Some(min_weight) = parse_weight_edit(hwnd, ID_MIN_WEIGHT, "整理最低权重") else {
        return;
    };
    push_undo();
    match crate::lexicon_organize(min_weight) {
        Ok(msg) => {
            set_text(hwnd, ID_RESULT, &msg);
            refresh(hwnd);
        }
        Err(e) => error_box(hwnd, &e),
    }
}

unsafe fn export_flow(hwnd: HWND) {
    let Some(path) = save_file_dialog(
        hwnd,
        "导出用户词库",
        "词库文本 (*.txt;*.tsv)\0*.txt;*.tsv\0所有文件 (*.*)\0*.*\0",
        "user-export.txt",
        "txt",
    ) else {
        return;
    };
    match crate::lexicon_export(&path) {
        Ok(msg) => set_text(hwnd, ID_RESULT, &msg),
        Err(e) => error_box(hwnd, &e),
    }
}

unsafe fn delete_flow(hwnd: HWND) {
    let lb = GetDlgItem(hwnd, ID_LIST);
    let sel = SendMessageW(lb, LB_GETCURSEL, 0, 0);
    if sel < 0 {
        error_box(hwnd, "请先在列表中选中要删除的条目。");
        return;
    }
    let entry = LEXICON.with(|s| {
        s.borrow()
            .as_ref()
            .and_then(|w| w.entries.get(sel as usize).cloned())
    });
    let Some(entry) = entry else {
        return;
    };
    push_undo();
    match crate::lexicon_remove(&entry.key, &entry.value) {
        Ok(msg) => {
            set_text(hwnd, ID_RESULT, &msg);
            refresh(hwnd);
        }
        Err(e) => error_box(hwnd, &e),
    }
}

unsafe fn selected_entry(hwnd: HWND) -> Option<UserEntry> {
    let lb = GetDlgItem(hwnd, ID_LIST);
    let sel = SendMessageW(lb, LB_GETCURSEL, 0, 0);
    if sel < 0 {
        return None;
    }
    LEXICON.with(|s| {
        s.borrow()
            .as_ref()
            .and_then(|w| w.entries.get(sel as usize).cloned())
    })
}

unsafe fn add_flow(hwnd: HWND) {
    push_undo();
    show_word_edit("", "", 5000, "影子输入法 - 新建词条");
    let _ = hwnd;
}

unsafe fn edit_flow(hwnd: HWND) {
    let Some(entry) = selected_entry(hwnd) else {
        error_box(hwnd, "请先在列表中选中要编辑的条目。");
        return;
    };
    push_undo();
    show_word_edit(&entry.key, &entry.value, entry.weight, "影子输入法 - 编辑词条");
}

unsafe fn undo_flow(hwnd: HWND) {
    let snapshot = LEXICON.with(|s| {
        s.borrow_mut()
            .as_mut()
            .and_then(|w| w.undo.pop())
    });
    let Some(snapshot) = snapshot else {
        set_text(hwnd, ID_RESULT, "没有可撤销的操作。");
        return;
    };
    match crate::lexicon_restore_entries(snapshot) {
        Ok(msg) => {
            set_text(hwnd, ID_RESULT, &msg);
            refresh(hwnd);
        }
        Err(e) => error_box(hwnd, &e),
    }
}

unsafe fn clear_flow(hwnd: HWND) {
    let ans = MessageBoxW(
        hwnd,
        wide("确定清空用户词库？\n清空前会自动备份为 user.yzu.bak。").as_ptr(),
        wide("词库管理").as_ptr(),
        MB_YESNO | MB_ICONQUESTION,
    );
    if ans != IDYES {
        return;
    }
    push_undo();
    match crate::lexicon_clear() {
        Ok(msg) => {
            set_text(hwnd, ID_RESULT, &msg);
            refresh(hwnd);
        }
        Err(e) => error_box(hwnd, &e),
    }
}

/// 打开快捷造词窗口（`Ctrl+=`，预填当前编码）。
pub fn show_quick_create(prefill_key: String) {
    unsafe {
        show_word_edit(&prefill_key, "", 5000, "影子输入法 - 快捷造词");
    }
}

/// 打开词条新建/编辑窗口（非模态）。
unsafe fn show_word_edit(key: &str, value: &str, weight: u32, title: &str) {
    // 已打开则复用并前置
    let existing = WORD_EDIT.with(|s| s.borrow().as_ref().map(|w| w.hwnd));
    if let Some(hwnd) = existing {
        SetWindowTextW(GetDlgItem(hwnd, ID_W_KEY), wide(key).as_ptr());
        SetWindowTextW(GetDlgItem(hwnd, ID_W_VALUE), wide(value).as_ptr());
        SetWindowTextW(
            GetDlgItem(hwnd, ID_W_WEIGHT),
            wide(&weight.to_string()).as_ptr(),
        );
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetForegroundWindow(hwnd);
        return;
    }
    let hinst = GetModuleHandleW(std::ptr::null());
    let cls = wide(WORD_CLASS);
    let icon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(word_edit_proc),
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
        WS_EX_APPWINDOW | WS_EX_TOPMOST,
        cls.as_ptr(),
        wide(title).as_ptr(),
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
    add_ctl(hwnd, "STATIC", "编码：", 0, 0, s(20), s(24), s(56), s(20), font);
    add_ctl(hwnd, "EDIT", key, edit_style, ID_W_KEY, s(80), s(20), s(320), s(24), font);
    add_ctl(hwnd, "STATIC", "词语：", 0, 0, s(20), s(60), s(56), s(20), font);
    add_ctl(hwnd, "EDIT", value, edit_style, ID_W_VALUE, s(80), s(56), s(320), s(24), font);
    add_ctl(hwnd, "STATIC", "权重：", 0, 0, s(20), s(96), s(56), s(20), font);
    add_ctl(
        hwnd,
        "EDIT",
        &weight.to_string(),
        edit_style,
        ID_W_WEIGHT,
        s(80),
        s(92),
        s(100),
        s(24),
        font,
    );
    add_ctl(
        hwnd,
        "STATIC",
        "编码按当前方案自动规范化；保存后立即生效并写入 user.yzu。",
        0,
        0,
        s(20),
        s(126),
        s(380),
        s(20),
        font,
    );
    add_ctl(
        hwnd,
        "BUTTON",
        "保存",
        (BS_DEFPUSHBUTTON as u32) | WS_TABSTOP,
        ID_W_SAVE,
        s(216),
        s(160),
        s(84),
        s(28),
        font,
    );
    add_ctl(
        hwnd,
        "BUTTON",
        "取消",
        (BS_PUSHBUTTON as u32) | WS_TABSTOP,
        ID_W_CANCEL,
        s(308),
        s(160),
        s(84),
        s(28),
        font,
    );
    WORD_EDIT.with(|st| {
        *st.borrow_mut() = Some(WordEditWin { hwnd, font });
    });
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: s(420),
        bottom: s(204),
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
    if key.is_empty() {
        SetFocus(GetDlgItem(hwnd, ID_W_KEY));
    } else {
        SetFocus(GetDlgItem(hwnd, ID_W_VALUE));
    }
}

unsafe fn word_edit_save(hwnd: HWND) {
    let key = get_text(hwnd, ID_W_KEY);
    let value = get_text(hwnd, ID_W_VALUE);
    let weight_text = get_text(hwnd, ID_W_WEIGHT);
    let weight = if weight_text.trim().is_empty() {
        5000
    } else {
        match weight_text.trim().parse::<u32>() {
            Ok(v) => v,
            Err(_) => {
                error_box(hwnd, "权重需为非负整数。");
                return;
            }
        }
    };
    match crate::lexicon_upsert(&key, &value, weight) {
        Ok(msg) => {
            DestroyWindow(hwnd);
            let lex = LEXICON.with(|s| s.borrow().as_ref().map(|w| w.hwnd));
            if let Some(lex_hwnd) = lex {
                if !lex_hwnd.is_null() {
                    set_text(lex_hwnd, ID_RESULT, &msg);
                    refresh(lex_hwnd);
                }
            }
        }
        Err(e) => error_box(hwnd, &e),
    }
}

unsafe extern "system" fn word_edit_proc(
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
                if id == ID_W_SAVE {
                    word_edit_save(hwnd);
                    return 0;
                }
                if id == ID_W_CANCEL {
                    DestroyWindow(hwnd);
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
            WORD_EDIT.with(|st| {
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

unsafe extern "system" fn lexicon_proc(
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
                match id {
                    ID_IMPORT_TXT => import_text_flow(hwnd),
                    ID_IMPORT_DB => import_db_flow(hwnd),
                    ID_ORGANIZE => organize_flow(hwnd),
                    ID_EXPORT => export_flow(hwnd),
                    ID_DELETE => delete_flow(hwnd),
                    ID_CLEAR => clear_flow(hwnd),
                    ID_ADD => add_flow(hwnd),
                    ID_EDIT => edit_flow(hwnd),
                    ID_UNDO => undo_flow(hwnd),
                    _ => {}
                }
            } else if id == ID_SEARCH && code == EN_CHANGE {
                refresh(hwnd);
            } else if id == ID_LIST && code == LBN_DBLCLK {
                // 双击列表条目进入编辑
                edit_flow(hwnd);
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            LEXICON.with(|st| {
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
