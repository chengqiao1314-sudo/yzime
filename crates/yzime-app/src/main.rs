//! 影子输入法原生重写 —— M1 主程序（绿色模式）。
//!
//! 线程模型：
//! - 钩子回调（`WH_KEYBOARD_LL`）只做按键分类/吞键判断，并把事件入队后立即返回；
//! - 主消息循环处理队列：更新编码、查询词典、刷新候选窗、`SendInput` 上屏。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod view;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use config::Config;
use view::{wide, CandView};
use yzime_core::{Candidate, Engine};
use yzime_dict::Dict;

const WM_APP_KEY: u32 = WM_APP + 1;
const HOTKEY_QUIT_VK: u32 = 0x51; // Q

/// 仅用于自动化测试：设置环境变量 `YZIME_TEST_INJECTED=1` 时接受注入按键。
static ACCEPT_INJECTED: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy)]
enum KeyEvent {
    Char(char),
    Backspace,
    Space,
    Enter,
    Esc,
    Digit(usize),
    Up,
    Down,
    PageUp,
    PageDown,
    Punct(char),
}

struct AppState {
    engine: Engine,
    cfg: Config,
    chinese: bool,
    enabled: bool,
    composing: bool,
    input: String,
    candidates: Vec<Candidate>,
    page: usize,
    selected: usize,
    lshift_down: bool,
    lshift_other: bool,
    queue: VecDeque<KeyEvent>,
    host: HWND,
    dirty: bool,
}

thread_local! {
    static STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

impl AppState {
    fn clear(&mut self) {
        self.input.clear();
        self.candidates.clear();
        self.page = 0;
        self.selected = 0;
        self.composing = false;
    }

    fn refresh_candidates(&mut self) {
        let res = self.engine.query(&self.input, 100);
        self.candidates = res.candidates;
        self.page = 0;
        self.selected = 0;
        self.composing = !self.input.is_empty();
    }

    fn page_count(&self) -> usize {
        let ps = self.cfg.page_size.max(1);
        if self.candidates.is_empty() {
            0
        } else {
            (self.candidates.len() + ps - 1) / ps
        }
    }

    fn page_len(&self) -> usize {
        let ps = self.cfg.page_size.max(1);
        let start = self.page * ps;
        if start >= self.candidates.len() {
            0
        } else {
            (self.candidates.len() - start).min(ps)
        }
    }

    fn push_event(&mut self, ev: KeyEvent) {
        let was_empty = self.queue.is_empty();
        self.queue.push_back(ev);
        if was_empty {
            unsafe {
                PostMessageW(self.host, WM_APP_KEY, 0, 0);
            }
        }
    }

    /// 在钩子回调中调用：决定是否吞掉按键，并只做入队。
    fn on_hook_key(&mut self, vk: u32, down: bool) -> bool {
        let ctrl = key_down(VK_CONTROL as i32);
        let alt = key_down(VK_MENU as i32);
        let win = key_down(VK_LWIN as i32) || key_down(VK_RWIN as i32);
        let shift = key_down(VK_SHIFT as i32);

        // 全局控制热键
        if down && ctrl && alt {
            if vk == VK_F12 as u32 {
                self.enabled = !self.enabled;
                if !self.enabled {
                    self.clear();
                    self.dirty = true;
                    CandView::hide();
                }
                return true;
            }
            if shift && vk == HOTKEY_QUIT_VK {
                unsafe {
                    PostQuitMessage(0);
                }
                return true;
            }
        }

        // 左 Shift 单击切换中英
        if vk == VK_LSHIFT as u32 {
            if down {
                self.lshift_down = true;
                self.lshift_other = false;
            } else {
                if self.lshift_down && !self.lshift_other {
                    self.chinese = !self.chinese;
                    self.clear();
                    self.dirty = true;
                    CandView::hide();
                }
                self.lshift_down = false;
            }
            return false;
        }
        if down && self.lshift_down {
            self.lshift_other = true;
        }

        if !self.enabled || !self.chinese {
            return false;
        }
        if ctrl || alt || win {
            return false;
        }
        // CapsLock 开启时字母直通（对应英文大写）
        if (unsafe { GetKeyState(VK_CAPITAL as i32) } as u16 & 1) != 0 && (0x41..=0x5A).contains(&vk) {
            return false;
        }

        match vk {
            0x41..=0x5A => {
                // A-Z
                if down {
                    let c = (b'a' + (vk - 0x41) as u8) as char;
                    self.push_event(KeyEvent::Char(c));
                }
                true
            }
            v if v == VK_BACK as u32 => {
                if self.composing {
                    if down {
                        self.push_event(KeyEvent::Backspace);
                    }
                    true
                } else {
                    false
                }
            }
            v if v == VK_SPACE as u32 => {
                if self.composing {
                    if down {
                        self.push_event(KeyEvent::Space);
                    }
                    true
                } else {
                    false
                }
            }
            v if v == VK_RETURN as u32 => {
                if self.composing {
                    if down {
                        self.push_event(KeyEvent::Enter);
                    }
                    true
                } else {
                    false
                }
            }
            v if v == VK_ESCAPE as u32 => {
                if self.composing {
                    if down {
                        self.push_event(KeyEvent::Esc);
                    }
                    true
                } else {
                    false
                }
            }
            0x30..=0x39 => {
                if self.composing {
                    if down {
                        let d = vk - 0x30;
                        let n = if d == 0 { 10 } else { d as usize };
                        self.push_event(KeyEvent::Digit(n));
                    }
                    true
                } else {
                    false
                }
            }
            v if v == VK_UP as u32 => {
                if self.composing {
                    if down {
                        self.push_event(KeyEvent::Up);
                    }
                    true
                } else {
                    false
                }
            }
            v if v == VK_DOWN as u32 => {
                if self.composing {
                    if down {
                        self.push_event(KeyEvent::Down);
                    }
                    true
                } else {
                    false
                }
            }
            v if v == VK_PRIOR as u32 || v == VK_OEM_MINUS as u32 => {
                if self.composing {
                    if down {
                        self.push_event(KeyEvent::PageUp);
                    }
                    true
                } else {
                    false
                }
            }
            v if v == VK_NEXT as u32 || v == VK_OEM_PLUS as u32 => {
                if self.composing {
                    if down {
                        self.push_event(KeyEvent::PageDown);
                    }
                    true
                } else {
                    false
                }
            }
            v if v == VK_OEM_COMMA as u32
                || v == VK_OEM_PERIOD as u32
                || v == VK_OEM_1 as u32
                || v == VK_OEM_2 as u32 =>
            {
                if down {
                    let ch = match vk {
                        x if x == VK_OEM_COMMA as u32 => {
                            if shift { '《' } else { '，' }
                        }
                        x if x == VK_OEM_PERIOD as u32 => {
                            if shift { '》' } else { '。' }
                        }
                        x if x == VK_OEM_1 as u32 => {
                            if shift { '：' } else { '；' }
                        }
                        _ => {
                            if shift { '？' } else { '、' }
                        }
                    };
                    self.push_event(KeyEvent::Punct(ch));
                }
                true
            }
            _ => false,
        }
    }

    /// 处理入队事件；返回需要上屏的文本。
    fn handle_event(&mut self, ev: KeyEvent) -> Option<String> {
        match ev {
            KeyEvent::Char(c) => {
                self.input.push(c);
                self.refresh_candidates();
                self.dirty = true;
                None
            }
            KeyEvent::Backspace => {
                self.input.pop();
                if self.input.is_empty() {
                    self.clear();
                } else {
                    self.refresh_candidates();
                }
                self.dirty = true;
                None
            }
            KeyEvent::Space => {
                if let Some(text) = self.take_selected_or_first() {
                    Some(text)
                } else if !self.input.is_empty() {
                    let raw = self.input.clone();
                    self.clear();
                    self.dirty = true;
                    Some(raw)
                } else {
                    None
                }
            }
            KeyEvent::Enter => {
                if self.input.is_empty() {
                    None
                } else {
                    let raw = self.input.clone();
                    self.clear();
                    self.dirty = true;
                    Some(raw)
                }
            }
            KeyEvent::Esc => {
                self.clear();
                self.dirty = true;
                None
            }
            KeyEvent::Digit(n) => {
                let idx = self.page * self.cfg.page_size + (n - 1);
                if n >= 1 && idx < self.candidates.len() {
                    let text = self.candidates[idx].value.clone();
                    self.clear();
                    self.dirty = true;
                    Some(text)
                } else {
                    None
                }
            }
            KeyEvent::Up => {
                if self.selected > 0 {
                    self.selected -= 1;
                    self.dirty = true;
                }
                None
            }
            KeyEvent::Down => {
                let len = self.page_len();
                if self.selected + 1 < len {
                    self.selected += 1;
                    self.dirty = true;
                }
                None
            }
            KeyEvent::PageUp => {
                if self.page > 0 {
                    self.page -= 1;
                    self.selected = 0;
                    self.dirty = true;
                }
                None
            }
            KeyEvent::PageDown => {
                if self.page + 1 < self.page_count() {
                    self.page += 1;
                    self.selected = 0;
                    self.dirty = true;
                }
                None
            }
            KeyEvent::Punct(ch) => {
                let mut prefix = String::new();
                if !self.input.is_empty() {
                    if let Some(text) = self.take_selected_or_first() {
                        prefix = text;
                    } else {
                        prefix = std::mem::take(&mut self.input);
                    }
                }
                self.clear();
                self.dirty = true;
                prefix.push(ch);
                Some(prefix)
            }
        }
    }

    fn take_selected_or_first(&mut self) -> Option<String> {
        if self.candidates.is_empty() {
            return None;
        }
        let ps = self.cfg.page_size.max(1);
        let idx = (self.page * ps + self.selected).min(self.candidates.len() - 1);
        let text = self.candidates[idx].value.clone();
        self.clear();
        self.dirty = true;
        Some(text)
    }
}

fn key_down(vk: i32) -> bool {
    unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 }
}

unsafe extern "system" fn keyboard_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code >= 0 {
        let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
        let injected =
            (kb.flags & LLKHF_INJECTED) != 0 && !ACCEPT_INJECTED.load(Ordering::Relaxed);
        if !injected {
            let msg = wparam as u32;
            let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
            if down || up {
                let consumed = STATE.with(|s| {
                    if let Some(st) = s.borrow_mut().as_mut() {
                        st.on_hook_key(kb.vkCode, down)
                    } else {
                        false
                    }
                });
                if consumed {
                    return 1;
                }
            }
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

unsafe extern "system" fn host_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_APP_KEY => {
            process_events();
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn process_events() {
    loop {
        let ev = STATE.with(|s| {
            s.borrow_mut()
                .as_mut()
                .and_then(|st| st.queue.pop_front())
        });
        let Some(ev) = ev else { break };
        let action = STATE.with(|s| {
            let mut b = s.borrow_mut();
            let st = b.as_mut().unwrap();
            st.handle_event(ev)
        });
        if let Some(text) = action {
            send_unicode(&text);
        }
        let dirty = STATE.with(|s| {
            let mut b = s.borrow_mut();
            let st = b.as_mut().unwrap();
            let d = st.dirty;
            st.dirty = false;
            d
        });
        if dirty {
            refresh_view();
        }
    }
}

fn refresh_view() {
    let (preedit, items, selected) = STATE.with(|s| {
        let b = s.borrow();
        let Some(st) = b.as_ref() else {
            return (String::new(), Vec::new(), 0);
        };
        if st.input.is_empty() || st.candidates.is_empty() {
            return (String::new(), Vec::new(), 0);
        }
        let ps = st.cfg.page_size.max(1);
        let start = st.page * ps;
        let end = (start + ps).min(st.candidates.len());
        let items: Vec<String> = (start..end)
            .enumerate()
            .map(|(i, idx)| format!("{}.{}", i + 1, st.candidates[idx].value))
            .collect();
        let sel = st.selected.min(items.len().saturating_sub(1));
        (st.input.clone(), items, sel)
    });
    if items.is_empty() {
        CandView::hide();
    } else {
        let caret = view::caret_pos();
        CandView::update(&preedit, &items, selected, caret);
    }
}

fn send_unicode(text: &str) {
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.is_empty() {
        return;
    }
    let mut inputs: Vec<INPUT> = Vec::with_capacity(units.len() * 2);
    for u in units {
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: 0,
                    wScan: u,
                    dwFlags: KEYEVENTF_UNICODE,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
        inputs.push(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: 0,
                    wScan: u,
                    dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    }
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        );
    }
}

fn exe_dir() -> PathBuf {
    let mut buf = vec![0u16; 1024];
    let len = unsafe { GetModuleFileNameW(std::ptr::null_mut(), buf.as_mut_ptr(), buf.len() as u32) };
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    PathBuf::from(path)
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn find_data_dir() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("Data"));
            candidates.push(dir.join("data"));
            candidates.push(dir.to_path_buf());
        }
    }
    let base = exe_dir();
    candidates.push(base.join("Data"));
    candidates.push(base.join("data"));
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("Data"));
        candidates.push(cwd.join("data"));
    }
    candidates
        .into_iter()
        .find(|d| d.join("pinyin.yzd").is_file())
}

fn main() {
    if std::env::var("YZIME_TEST_INJECTED").is_ok() {
        ACCEPT_INJECTED.store(true, Ordering::Relaxed);
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    // 单实例
    let mutex_name = wide("Local\\YzimeNativeSingleInstance");
    let _mutex = unsafe { CreateMutexW(std::ptr::null(), 1, mutex_name.as_ptr()) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return;
    }

    let Some(data_dir) = find_data_dir() else {
        unsafe {
            let msg = wide("未找到 Data\\pinyin.yzd。\n请先运行 yzdict 将影子词库转换为 pinyin.yzd 并放入 Data 目录。");
            let title = wide("Yzime Native");
            MessageBoxW(
                std::ptr::null_mut(),
                msg.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
        return;
    };
    let cfg = Config::load(&data_dir.join("Yzime.ini"));
    let dict_path = data_dir.join("pinyin.yzd");
    let dict = match Dict::open(&dict_path) {
        Ok(d) => d,
        Err(e) => {
            unsafe {
                let msg = wide(&format!("加载词典失败: {e}"));
                let title = wide("Yzime Native");
                MessageBoxW(
                    std::ptr::null_mut(),
                    msg.as_ptr(),
                    title.as_ptr(),
                    MB_OK | MB_ICONERROR,
                );
            }
            return;
        }
    };
    let engine = Engine::new(dict, cfg.scheme, cfg.fuzzy);

    // 创建候选窗与宿主窗口
    if !CandView::create(&cfg) {
        return;
    }
    let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
    let host_cls = wide("YzimeNativeHost");
    let host = unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(host_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: host_cls.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        let _ = RegisterClassExW(&wc);
        let h = CreateWindowExW(
            0,
            host_cls.as_ptr(),
            wide("YzimeNativeHost").as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );
        if h.is_null() {
            return;
        }
        h
    };

    STATE.with(|s| {
        *s.borrow_mut() = Some(AppState {
            engine,
            cfg,
            chinese: true,
            enabled: true,
            composing: false,
            input: String::new(),
            candidates: Vec::new(),
            page: 0,
            selected: 0,
            lshift_down: false,
            lshift_other: false,
            queue: VecDeque::new(),
            host,
            dirty: false,
        });
    });

    let hook = unsafe {
        SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), hinst, 0)
    };
    if hook.is_null() {
        unsafe {
            let msg = wide("安装键盘钩子失败");
            let title = wide("Yzime Native");
            MessageBoxW(
                std::ptr::null_mut(),
                msg.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
        return;
    }

    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        UnhookWindowsHookEx(hook);
    }
}
