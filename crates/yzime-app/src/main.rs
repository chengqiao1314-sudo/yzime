//! 影子输入法原生重写 —— M2 主程序（绿色模式）。
//!
//! 线程模型：
//! - 钩子回调（`WH_KEYBOARD_LL`）只做按键分类/吞键判断，并把事件入队后立即返回；
//! - 主消息循环处理队列：更新编码、查询词典、刷新候选窗、`SendInput` 上屏；
//! - 自学习/调频写入内存用户层，由定时器批量提交给后台线程原子落盘。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod float;
mod lexicon;
mod settings;
mod skin;
mod tray;
mod view;

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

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
use yzime_core::vocab::{
    backup_user_file, merge_entries, organize_user, parse_text_entries, ImportOptions,
    OrganizeOptions,
};
use yzime_core::{
    AsyncSaver, Candidate, CandidateSource, Engine, FreqOptions, Fuzzy, Fzm, PhraseTable, S2t,
    Scheme, UserDb, UserEntry,
};
use yzime_dict::sqlite::SqliteDb;
use yzime_dict::Dict;

const WM_APP_KEY: u32 = WM_APP + 1;
const HOTKEY_QUIT_VK: u32 = 0x51; // Q
const TIMER_SAVE: usize = 1;

/// 仅用于自动化测试：设置环境变量 `YZIME_TEST_INJECTED=1` 时接受注入按键。
static ACCEPT_INJECTED: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone)]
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
    Punct(String),
    /// 非输入状态下 Backspace 撤销刚自学习的新词（按键本身仍透传）
    UndoLearn,
    /// 编码回改：光标左/右移动
    Left,
    Right,
    /// 编码回改：Ctrl+字母定位到该字母之后
    MoveCaret(char),
    /// 输入中 Ctrl+数字（置顶）/ Ctrl+Alt+数字（删除候选）
    CtrlDigit(usize, bool),
    /// 快捷造词（Ctrl+=）
    QuickWord,
    /// `'` 进入/退出临时英文模式
    ToggleEnglish,
}

/// 一次输入会话内的选词记录（用于组词自学习）与最近学习词的可撤销信息。
#[derive(Default)]
struct LearnState {
    keys: Vec<String>,
    value: String,
    count: usize,
    /// 本次输入是否含 `\`（辅助码/命令），含 `\` 时单次选词也学习
    saw_backslash: bool,
    undo: Option<UndoEntry>,
}

struct UndoEntry {
    key: String,
    value: String,
    deadline: Instant,
}

impl LearnState {
    /// 结束本次会话：满足条件时学习新词，返回 `(key, value)`。
    fn finish(&mut self, learning: bool, engine: &mut Engine) -> Option<(String, String)> {
        let count = std::mem::take(&mut self.count);
        let keys = std::mem::take(&mut self.keys);
        let value = std::mem::take(&mut self.value);
        let saw_backslash = std::mem::take(&mut self.saw_backslash);
        if !learning || keys.is_empty() || value.is_empty() || !(count > 1 || saw_backslash) {
            return None;
        }
        if value.chars().count() >= 9 {
            return None;
        }
        let key = keys.join("'");
        if engine.learn(&key, &value).is_some() {
            self.undo = Some(UndoEntry {
                key: key.clone(),
                value: value.clone(),
                deadline: Instant::now() + Duration::from_secs(5),
            });
            Some((key, value))
        } else {
            None
        }
    }

    /// 放弃本次会话（Esc/Enter/清空等），不学习。
    fn abort(&mut self) {
        self.keys.clear();
        self.value.clear();
        self.count = 0;
        self.saw_backslash = false;
    }

    fn push(&mut self, key: &str, value: &str) {
        self.keys.push(key.to_string());
        self.value.push_str(value);
        self.count += 1;
    }
}

struct AppState {
    engine: Engine,
    cfg: Config,
    s2t: S2t,
    chinese: bool,
    enabled: bool,
    composing: bool,
    input: String,
    /// 编码回改光标位置（字节下标，输入仅 ASCII）
    caret: usize,
    /// 临时英文模式（`'` 引导）
    english_mode: bool,
    /// 自定义中文标点映射（`Data/@punct.txt`，ASCII 字符 → 输出文本）
    punct: HashMap<char, String>,
    candidates: Vec<Candidate>,
    page: usize,
    selected: usize,
    lshift_down: bool,
    lshift_other: bool,
    queue: VecDeque<KeyEvent>,
    host: HWND,
    dirty: bool,
    learn: LearnState,
    user_path: PathBuf,
    saver: AsyncSaver,
    user_dirty: bool,
    /// 状态变化后待刷新托盘图标（钩子回调中只置标记，主线程再更新）
    tray_dirty: bool,
    /// Data 目录（配置与扩展数据）
    data_dir: PathBuf,
    /// 托盘图标当前是否已添加
    tray_added: bool,
    /// 悬浮图标当前是否已创建
    float_added: bool,
}

thread_local! {
    static STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

impl AppState {
    fn clear(&mut self) {
        self.input.clear();
        self.caret = 0;
        self.english_mode = false;
        self.candidates.clear();
        self.page = 0;
        self.selected = 0;
        self.composing = false;
    }

    fn refresh_candidates(&mut self) {
        if self.english_mode {
            let mut cands = self.engine.query_english(&self.input, 100);
            if cands.is_empty() && !self.input.is_empty() {
                cands.push(Candidate {
                    value: self.input.clone(),
                    key: self.input.clone(),
                    weight: 0,
                    source: CandidateSource::Raw,
                    rest_letters: 0,
                });
            }
            self.candidates = cands;
        } else {
            let res = self.engine.query(&self.input, 100);
            self.candidates = res.candidates;
        }
        self.page = 0;
        self.selected = 0;
        self.composing = !self.input.is_empty();
    }

    fn sync_user_dirty(&mut self) {
        if self.engine.user().is_dirty() {
            self.user_dirty = true;
        }
    }

    /// 切换中/英（不直接操作托盘，由主线程 sync_tray 刷新）。
    fn set_chinese(&mut self, chinese: bool) {
        if self.chinese == chinese {
            return;
        }
        self.chinese = chinese;
        self.learn.abort();
        self.clear();
        self.dirty = true;
        CandView::hide();
        self.tray_dirty = true;
    }

    /// 启用/停用输入法。
    fn set_enabled(&mut self, enabled: bool) {
        if self.enabled == enabled {
            return;
        }
        self.enabled = enabled;
        if !enabled {
            self.learn.abort();
            self.clear();
            self.dirty = true;
            CandView::hide();
        }
        self.tray_dirty = true;
    }

    /// 在主线程中刷新托盘与悬浮状态图标。
    fn sync_tray(&mut self) {
        if self.tray_dirty {
            self.tray_dirty = false;
            if self.tray_added {
                tray::update(self.host, self.chinese, self.enabled);
            }
            if self.float_added {
                float::update(self.chinese, self.enabled);
            }
        }
    }

    /// 选中候选：上屏、调频、累积组词会话；部分匹配时保留剩余编码继续组词。
    fn select_candidate(&mut self, idx: usize) -> Option<String> {
        if self.candidates.is_empty() {
            return None;
        }
        let cand = self.candidates[idx.min(self.candidates.len() - 1)].clone();
        let text = cand.value.clone();

        // 自定义短语（含 000 自动上屏）/ 符号 / 原始输入回退 / 英文词库 / z 引导拼音：
        // 直接上屏，不参与调频与自学习
        if matches!(
            cand.source,
            CandidateSource::Custom
                | CandidateSource::CustomAuto
                | CandidateSource::Symbol
                | CandidateSource::Raw
                | CandidateSource::English
                | CandidateSource::ZPinyin
        ) {
            self.learn.abort();
            self.clear();
            self.dirty = true;
            return Some(text);
        }

        // 自定义短语模拟按键（备注含 `{}`）
        if cand.source == CandidateSource::CustomKey {
            self.learn.abort();
            self.clear();
            self.dirty = true;
            send_key_spec(&text);
            return None;
        }

        // 含 `\`（辅助码）时单次选词也触发学习
        if self.input.contains('\\') {
            self.learn.saw_backslash = true;
        }

        // 动态调频（Wordfrequency）
        if self.cfg.wordfrequency {
            let opts = FreqOptions {
                tofirst: self.cfg.tofirst,
                fixedword: self.cfg.fixedword,
                decfre: self.cfg.decfre,
            };
            self.engine.adjust_frequency(&cand.key, &cand.value, opts);
            self.sync_user_dirty();
        }

        // 记录本次会话的选词（组词自学习，仅拼音类方案）
        let learnable = self.engine.scheme() == Scheme::Pinyin
            || self.engine.scheme().shuangpin_layout().is_some();
        if learnable {
            self.learn.push(&cand.key, &cand.value);
        }

        if cand.rest_letters > 0 {
            let remaining = remaining_input(&self.input, cand.rest_letters);
            if !remaining.is_empty() {
                self.input = remaining;
                self.caret = self.input.len();
                self.refresh_candidates();
                self.dirty = true;
                return Some(text);
            }
        }

        // 编码全部消耗：结束会话，满足条件则学习新词
        if learnable && self.cfg.learning && (self.learn.count > 1 || self.learn.saw_backslash) {
            if self.learn.finish(self.cfg.learning, &mut self.engine).is_some() {
                self.sync_user_dirty();
            }
        } else {
            self.learn.abort();
        }
        self.clear();
        self.dirty = true;
        Some(text)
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
        // 焦点在设置/词库管理窗口内时放行所有按键，避免输入被钩子截获
        if settings::owns_foreground() || lexicon::owns_foreground() || skin::owns_foreground() {
            return false;
        }
        let ctrl = key_down(VK_CONTROL as i32);
        let alt = key_down(VK_MENU as i32);
        let win = key_down(VK_LWIN as i32) || key_down(VK_RWIN as i32);
        let shift = key_down(VK_SHIFT as i32);

        // 全局控制热键
        if down && ctrl && alt {
            if vk == VK_F12 as u32 {
                let target = !self.enabled;
                self.set_enabled(target);
                unsafe {
                    PostMessageW(self.host, WM_APP_KEY, 0, 0);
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
                    let target = !self.chinese;
                    self.set_chinese(target);
                    unsafe {
                        PostMessageW(self.host, WM_APP_KEY, 0, 0);
                    }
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
        // 组合键：快捷造词、候选置顶/删除、编码回改定位
        if ctrl && !win {
            if alt {
                if (0x30..=0x39).contains(&vk)
                    && self.composing
                    && !self.candidates.is_empty()
                {
                    if down {
                        let d = vk - 0x30;
                        let n = if d == 0 { 10 } else { d as usize };
                        self.push_event(KeyEvent::CtrlDigit(n, true));
                    }
                    return true;
                }
                return false;
            }
            if vk == VK_OEM_PLUS as u32 {
                if down {
                    self.push_event(KeyEvent::QuickWord);
                }
                return true;
            }
            if (0x30..=0x39).contains(&vk) && self.composing && !self.candidates.is_empty() {
                if down {
                    let d = vk - 0x30;
                    let n = if d == 0 { 10 } else { d as usize };
                    self.push_event(KeyEvent::CtrlDigit(n, false));
                }
                return true;
            }
            if (0x41..=0x5A).contains(&vk) && self.composing && !self.input.is_empty() {
                if down {
                    let c = (b'a' + (vk - 0x41) as u8) as char;
                    self.push_event(KeyEvent::MoveCaret(c));
                }
                return true;
            }
            return false;
        }
        if alt || win {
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
            v if v == VK_OEM_5 as u32 => {
                // 反斜杠：辅助码分隔 / `\` 符号命令
                if down {
                    self.push_event(KeyEvent::Char('\\'));
                }
                true
            }
            v if v == VK_OEM_7 as u32 => {
                // `'`：空编码时进入/退出临时英文模式；输入中作为中文引号顶屏
                if down {
                    if self.english_mode {
                        if self.input.is_empty() {
                            self.push_event(KeyEvent::ToggleEnglish);
                        } else {
                            self.push_event(KeyEvent::Char('\''));
                        }
                    } else if self.input.is_empty() {
                        self.push_event(KeyEvent::ToggleEnglish);
                    } else {
                        let ch = if shift { "“”" } else { "‘’" };
                        self.push_event(KeyEvent::Punct(ch.to_string()));
                    }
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
                    // 5 秒内按 Backspace：撤销刚自学习的新词（按键本身透传）
                    if down {
                        if let Some(u) = &self.learn.undo {
                            if Instant::now() <= u.deadline {
                                self.push_event(KeyEvent::UndoLearn);
                            }
                        }
                    }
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
                if self.composing || self.english_mode {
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
            v if v == VK_LEFT as u32 => {
                if self.composing {
                    if down {
                        self.push_event(KeyEvent::Left);
                    }
                    true
                } else {
                    false
                }
            }
            v if v == VK_RIGHT as u32 => {
                if self.composing {
                    if down {
                        self.push_event(KeyEvent::Right);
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
            v if v == VK_OEM_1 as u32
                && self.composing
                && !self.english_mode
                && matches!(
                    self.engine.scheme(),
                    Scheme::Microsoft | Scheme::Sogou
                ) =>
            {
                // 微软/搜狗双拼用 `;` 表示 ing
                if down {
                    self.push_event(KeyEvent::Char(';'));
                }
                true
            }
            v if v == VK_OEM_COMMA as u32
                || v == VK_OEM_PERIOD as u32
                || v == VK_OEM_1 as u32
                || v == VK_OEM_2 as u32 =>
            {
                if down {
                    let (ascii, default_cn) = cn_punct(vk, shift);
                    let text = if self.english_mode {
                        ascii.to_string()
                    } else if let Some(custom) = self.punct.get(&ascii) {
                        custom.clone()
                    } else {
                        default_cn.to_string()
                    };
                    self.push_event(KeyEvent::Punct(text));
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
                let pos = self.caret.min(self.input.len());
                self.input.insert(pos, c);
                self.caret = pos + c.len_utf8();
                self.refresh_candidates();
                self.dirty = true;
                if !self.english_mode {
                    // 自定义短语备注 000：精确匹配后自动上屏
                    if self
                        .candidates
                        .first()
                        .map(|c| {
                            c.source == CandidateSource::CustomAuto
                                || (c.source == CandidateSource::CustomKey
                                    && c.weight == 1_000_000)
                        })
                        .unwrap_or(false)
                    {
                        return self.select_candidate(0);
                    }
                    // 形码四码无重码自动上屏
                    if self.cfg.four_code_commit
                        && self.engine.scheme().is_wubi()
                        && self.input.len() == 4
                        && self.candidates.len() == 1
                    {
                        return self.select_candidate(0);
                    }
                }
                None
            }
            KeyEvent::Backspace => {
                if self.caret > 0 {
                    let prev = self.input[..self.caret]
                        .char_indices()
                        .last()
                        .map(|(i, _)| i)
                        .unwrap_or(0);
                    self.input.remove(prev);
                    self.caret = prev;
                }
                if self.input.is_empty() {
                    self.learn.abort();
                    self.clear();
                } else {
                    self.refresh_candidates();
                }
                self.dirty = true;
                None
            }
            KeyEvent::Left => {
                if self.caret > 0 {
                    self.caret = self.input[..self.caret]
                        .char_indices()
                        .last()
                        .map(|(i, _)| i)
                        .unwrap_or(0);
                    self.dirty = true;
                }
                None
            }
            KeyEvent::Right => {
                if self.caret < self.input.len() {
                    let ch_len = self.input[self.caret..]
                        .chars()
                        .next()
                        .map(|c| c.len_utf8())
                        .unwrap_or(0);
                    self.caret += ch_len;
                    self.dirty = true;
                }
                None
            }
            KeyEvent::MoveCaret(letter) => {
                // 定位到当前光标之后该字母的下一个位置；找不到则从头查找
                let tail = &self.input[self.caret.min(self.input.len())..];
                let pos = tail
                    .find(letter)
                    .map(|i| self.caret + i + 1)
                    .or_else(|| self.input.find(letter).map(|i| i + 1));
                if let Some(p) = pos {
                    self.caret = p;
                    self.dirty = true;
                }
                None
            }
            KeyEvent::CtrlDigit(n, alt) => {
                let idx = self.page * self.cfg.page_size + (n.saturating_sub(1));
                if n >= 1 && idx < self.candidates.len() {
                    let cand = self.candidates[idx].clone();
                    let editable = matches!(
                        cand.source,
                        CandidateSource::Exact
                            | CandidateSource::Prefix
                            | CandidateSource::Single
                            | CandidateSource::Jianpin
                    );
                    if editable {
                        let changed = if alt {
                            self.engine.hide_entry(&cand.key, &cand.value)
                        } else {
                            self.engine.promote_entry(&cand.key, &cand.value)
                        };
                        if changed {
                            self.sync_user_dirty();
                            self.refresh_candidates();
                            self.dirty = true;
                        }
                    }
                }
                None
            }
            KeyEvent::QuickWord => {
                let prefill = self.input.clone();
                self.learn.abort();
                self.clear();
                self.dirty = true;
                crate::lexicon::show_quick_create(prefill);
                None
            }
            KeyEvent::ToggleEnglish => {
                if self.english_mode {
                    self.clear();
                } else {
                    self.input.clear();
                    self.caret = 0;
                    self.candidates.clear();
                    self.page = 0;
                    self.selected = 0;
                    self.composing = false;
                    self.english_mode = true;
                }
                self.dirty = true;
                None
            }
            KeyEvent::Space => {
                if !self.input.is_empty() && !self.candidates.is_empty() {
                    self.select_current()
                } else if !self.input.is_empty() {
                    let raw = self.input.clone();
                    self.learn.abort();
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
                    self.learn.abort();
                    self.clear();
                    self.dirty = true;
                    Some(raw)
                }
            }
            KeyEvent::Esc => {
                self.learn.abort();
                self.clear();
                self.dirty = true;
                None
            }
            KeyEvent::Digit(n) => {
                let idx = self.page * self.cfg.page_size + (n - 1);
                if n >= 1 && idx < self.candidates.len() {
                    self.select_candidate(idx)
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
            KeyEvent::Punct(text) => {
                let mut prefix = String::new();
                if !self.input.is_empty() {
                    if !self.candidates.is_empty() {
                        if let Some(out) = self.select_current() {
                            prefix.push_str(&out);
                        }
                    }
                    // 标点结束输入：剩余编码原样上屏，不继续学习
                    if !self.input.is_empty() {
                        prefix.push_str(&self.input);
                    }
                    self.learn.abort();
                    self.clear();
                }
                self.dirty = true;
                prefix.push_str(&text);
                Some(prefix)
            }
            KeyEvent::UndoLearn => {
                if let Some(u) = self.learn.undo.take() {
                    if Instant::now() <= u.deadline && self.engine.remove_user(&u.key, &u.value) {
                        self.sync_user_dirty();
                    }
                }
                None
            }
        }
    }

    fn select_current(&mut self) -> Option<String> {
        if self.candidates.is_empty() {
            return None;
        }
        let ps = self.cfg.page_size.max(1);
        let idx = (self.page * ps + self.selected).min(self.candidates.len() - 1);
        self.select_candidate(idx)
    }
}

/// 取原始编码末尾 `rest_letters` 个字母作为剩余编码。
/// 默认标点映射：返回 (英文半角字符, 中文默认输出)。
fn cn_punct(vk: u32, shift: bool) -> (char, &'static str) {
    match vk {
        x if x == VK_OEM_COMMA as u32 => {
            if shift {
                ('<', "《")
            } else {
                (',', "，")
            }
        }
        x if x == VK_OEM_PERIOD as u32 => {
            if shift {
                ('>', "》")
            } else {
                ('.', "。")
            }
        }
        x if x == VK_OEM_1 as u32 => {
            if shift {
                (':', "：")
            } else {
                (';', "；")
            }
        }
        _ => {
            if shift {
                ('?', "？")
            } else {
                ('/', "、")
            }
        }
    }
}

/// 加载自定义标点 `Data/@punct.txt`：每行 `ASCII字符<TAB>输出文本`。
fn load_punct(path: &Path) -> HashMap<char, String> {
    let mut map = HashMap::new();
    let Ok(text) = std::fs::read_to_string(path) else {
        return map;
    };
    for raw in text.trim_start_matches('\u{feff}').lines() {
        let line = raw.trim_end_matches(['\r', '\n']);
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with(';') {
            continue;
        }
        let parts: Vec<&str> = if line.contains('\t') {
            line.splitn(2, '\t').collect()
        } else {
            line.splitn(2, '=').collect()
        };
        if parts.len() < 2 {
            continue;
        }
        let Some(k) = parts[0].trim().chars().next() else {
            continue;
        };
        let v = parts[1].trim();
        if !v.is_empty() {
            map.insert(k, v.to_string());
        }
    }
    map
}

/// 发送一组按键规格（自定义短语备注含 `{}`），支持 `{Enter}`、`{End}+{Home}{Del}` 等。
fn send_key_spec(spec: &str) {
    let chars: Vec<char> = spec.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '{' {
            if let Some(end) = chars[i + 1..].iter().position(|&c| c == '}') {
                let token: String = chars[i + 1..i + 1 + end].iter().collect();
                if let Some(vk) = key_token_vk(token.trim()) {
                    send_vk(vk);
                }
                i = i + 1 + end + 1;
                continue;
            }
        }
        i += 1;
    }
}

fn key_token_vk(token: &str) -> Option<u16> {
    let t = token.to_ascii_lowercase();
    let vk = match t.as_str() {
        "enter" | "return" => VK_RETURN,
        "tab" => VK_TAB,
        "esc" | "escape" => VK_ESCAPE,
        "space" => VK_SPACE,
        "backspace" | "bs" => VK_BACK,
        "del" | "delete" => VK_DELETE,
        "home" => VK_HOME,
        "end" => VK_END,
        "left" => VK_LEFT,
        "right" => VK_RIGHT,
        "up" => VK_UP,
        "down" => VK_DOWN,
        "f1" => VK_F1,
        "f2" => VK_F2,
        "f3" => VK_F3,
        "f4" => VK_F4,
        "f5" => VK_F5,
        "f6" => VK_F6,
        "f7" => VK_F7,
        "f8" => VK_F8,
        "f9" => VK_F9,
        "f10" => VK_F10,
        "f11" => VK_F11,
        "f12" => VK_F12,
        _ => return None,
    };
    Some(vk)
}

fn send_vk(vk: u16) {
    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: 0,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
    ];
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        );
    }
}

fn remaining_input(input: &str, rest_letters: usize) -> String {
    let letters: Vec<char> = input
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .collect();
    if rest_letters == 0 {
        return String::new();
    }
    if rest_letters >= letters.len() {
        return letters.into_iter().collect();
    }
    letters[letters.len() - rest_letters..].iter().collect()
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
        WM_TIMER => {
            if wparam == TIMER_SAVE {
                flush_user();
            }
            0
        }
        tray::WM_TRAY => {
            match lparam as u32 {
                WM_LBUTTONUP => toggle_chinese_from_status(),
                WM_RBUTTONUP => show_status_menu(hwnd),
                _ => {}
            }
            0
        }
        float::WM_FLOAT_ACTION => {
            match wparam {
                float::FLOAT_ACT_TOGGLE_ZH => toggle_chinese_from_status(),
                float::FLOAT_ACT_MENU => show_status_menu(hwnd),
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// 托盘/悬浮图标左键：切换中/英。
fn toggle_chinese_from_status() {
    STATE.with(|s| {
        let mut b = s.borrow_mut();
        let Some(st) = b.as_mut() else { return };
        let target = !st.chinese;
        st.set_chinese(target);
        st.sync_tray();
    });
}

/// 托盘/悬浮图标右键：弹出菜单并执行命令。
fn show_status_menu(hwnd: HWND) {
    let info = STATE.with(|s| s.borrow().as_ref().map(|st| (st.chinese, st.enabled)));
    let Some((chinese, enabled)) = info else {
        return;
    };
    let Some(cmd) = tray::show_menu(hwnd, chinese, enabled) else {
        return;
    };
    if matches!(cmd, tray::TrayCommand::Settings) {
        open_settings();
        return;
    }
    STATE.with(|s| {
        let mut b = s.borrow_mut();
        let Some(st) = b.as_mut() else { return };
        match cmd {
            tray::TrayCommand::Chinese => st.set_chinese(true),
            tray::TrayCommand::English => st.set_chinese(false),
            tray::TrayCommand::ToggleEnabled => {
                let target = !st.enabled;
                st.set_enabled(target);
            }
            tray::TrayCommand::Settings => {}
            tray::TrayCommand::Quit => unsafe {
                PostQuitMessage(0);
            },
        }
        st.sync_tray();
    });
}

/// 打开设置窗口：先结束当前输入会话并隐藏候选窗。
fn open_settings() {
    let cfg = STATE.with(|s| {
        let mut b = s.borrow_mut();
        let Some(st) = b.as_mut() else {
            return None;
        };
        st.learn.abort();
        st.clear();
        st.dirty = true;
        CandView::hide();
        Some(st.cfg.clone())
    });
    if let Some(cfg) = cfg {
        settings::show(&cfg);
    }
}

/// 应用设置面板提交的修改：校验词典、写回 Yzime.ini 并热重载各组件。
pub fn apply_settings(form: settings::SettingsForm) -> Result<(), String> {
    let Some(old) = current_config() else {
        return Ok(());
    };
    let mut new_cfg = old;
    let choice_key = crate::config::SCHEME_CHOICES
        .get(form.scheme_idx)
        .map(|c| c.0)
        .unwrap_or("pinyin");
    let (scheme, dict_file) = crate::config::scheme_from_key(choice_key);
    new_cfg.scheme = scheme;
    new_cfg.dict_file = dict_file.to_string();
    new_cfg.font_name = form.font_name;
    new_cfg.font_size = form.font_size.clamp(10, 48);
    new_cfg.page_size = form.page_size.clamp(1, 9);
    new_cfg.traditional = form.traditional;
    new_cfg.fuzhuma = form.fuzhuma;
    new_cfg.fuzzy = if form.fuzzy {
        Fuzzy::common()
    } else {
        Fuzzy::none()
    };
    new_cfg.learning = form.learning;
    new_cfg.wordfrequency = form.wordfrequency;
    new_cfg.decfre = form.decfre;
    new_cfg.fixedword = form.fixedword;
    new_cfg.tofirst = form.tofirst;
    new_cfg.show_float = form.show_float;
    new_cfg.show_tray = form.show_tray;
    new_cfg.four_code_commit = form.four_code_commit;
    new_cfg.z_guide_pinyin = form.z_guide_pinyin;
    apply_config(new_cfg)
}

/// 返回当前生效配置的副本（外观设置窗口使用）。
pub fn current_config() -> Option<Config> {
    STATE.with(|s| s.borrow().as_ref().map(|st| st.cfg.clone()))
}

/// 校验并应用一份完整配置：写回 `Yzime.ini` 并热重载各组件。
pub fn apply_config(new_cfg: Config) -> Result<(), String> {
    STATE.with(|s| {
        let mut b = s.borrow_mut();
        let Some(st) = b.as_mut() else {
            return Ok(());
        };
        let old = st.cfg.clone();

        // 方案/词典变化：先尝试加载新词典；失败则不保存、不改动当前状态
        let scheme_changed = new_cfg.scheme != old.scheme || new_cfg.dict_file != old.dict_file;
        let new_dict = if scheme_changed {
            let path = st.data_dir.join(&new_cfg.dict_file);
            match Dict::open(&path) {
                Ok(d) => Some(d),
                Err(e) => {
                    return Err(format!(
                        "加载词典 {} 失败：{e}\n请先构建该词典或选择其它方案。",
                        new_cfg.dict_file
                    ))
                }
            }
        } else {
            None
        };

        if let Err(e) = new_cfg.save_to(&st.data_dir.join("Yzime.ini")) {
            return Err(format!("保存配置失败：{e}"));
        }

        // 结束当前输入会话并隐藏候选窗
        st.learn.abort();
        st.clear();
        st.dirty = true;
        CandView::hide();

        // 热重载引擎
        if let Some(d) = new_dict {
            st.engine.replace_dict(d, new_cfg.scheme, new_cfg.fuzzy);
        } else if new_cfg.fuzzy != old.fuzzy {
            st.engine.set_fuzzy(new_cfg.fuzzy);
        }
        st.engine.set_z_guide(new_cfg.z_guide_pinyin);
        if new_cfg.fuzhuma != old.fuzhuma {
            let fzm = if new_cfg.fuzhuma {
                Fzm::load(&st.data_dir.join("@fzm.txt"))
            } else {
                Fzm::default()
            };
            st.engine.set_fzm(fzm);
        }
        if new_cfg.traditional != old.traditional {
            st.s2t = if new_cfg.traditional {
                S2t::load(&st.data_dir.join("@s2t.txt"))
            } else {
                S2t::default()
            };
        }
        // 候选窗外观变化：重建窗口与字体/画刷
        let view_changed = new_cfg.font_name != old.font_name
            || new_cfg.font_size != old.font_size
            || new_cfg.bg != old.bg
            || new_cfg.text != old.text
            || new_cfg.focus_bg != old.focus_bg
            || new_cfg.focus_text != old.focus_text
            || new_cfg.code_color != old.code_color
            || new_cfg.border != old.border
            || new_cfg.pad_x != old.pad_x
            || new_cfg.pad_y != old.pad_y
            || new_cfg.gap != old.gap
            || new_cfg.item_pad_x != old.item_pad_x
            || new_cfg.row_gap != old.row_gap
            || new_cfg.row_pad_y != old.row_pad_y
            || new_cfg.border_width != old.border_width;
        if view_changed {
            CandView::recreate(&new_cfg);
        }
        // 状态图标显隐
        if new_cfg.show_tray != old.show_tray {
            if new_cfg.show_tray {
                tray::add(st.host, st.chinese, st.enabled);
                st.tray_added = true;
            } else {
                tray::remove(st.host);
                st.tray_added = false;
            }
        }
        if new_cfg.show_float != old.show_float {
            if new_cfg.show_float {
                st.float_added = float::create(st.host, st.chinese, st.enabled);
            } else {
                float::destroy();
                st.float_added = false;
            }
        }
        st.cfg = new_cfg;
        st.tray_dirty = true;
        st.sync_tray();
        Ok(())
    })
}

/// 在用户层副本上执行修改：同步落盘当前状态 → 备份 → 原子写入新状态 → 热重载引擎。
fn commit_user<F>(edit: F) -> Result<String, String>
where
    F: FnOnce(&UserDb, &Engine) -> Result<(UserDb, String), String>,
{
    STATE.with(|s| {
        let mut b = s.borrow_mut();
        let Some(st) = b.as_mut() else {
            return Err("输入法尚未初始化".to_string());
        };
        let current = st.engine.user().clone();
        let (new_user, msg) = edit(&current, &st.engine)?;
        // 先等待此前排队的异步保存完成并把内存最新状态落盘，再备份，最后写入新状态
        st.saver
            .save_and_wait(st.user_path.clone(), current.serialize());
        if let Err(e) = backup_user_file(&st.user_path) {
            return Err(format!("备份用户词库失败：{e}"));
        }
        st.saver
            .save_and_wait(st.user_path.clone(), new_user.serialize());
        st.engine.replace_user(new_user);
        st.user_dirty = false;
        st.learn.abort();
        st.clear();
        st.dirty = true;
        CandView::hide();
        Ok(msg)
    })
}

/// 词库管理窗口读取当前用户层快照（最多前 `MAX_LIST` 条）。
pub fn lexicon_snapshot() -> Option<lexicon::LexiconSnapshot> {
    STATE.with(|s| {
        let b = s.borrow();
        let st = b.as_ref()?;
        let total = st.engine.user().len();
        let entries: Vec<UserEntry> = st
            .engine
            .user()
            .entries()
            .iter()
            .take(lexicon::MAX_LIST)
            .cloned()
            .collect();
        Some(lexicon::LexiconSnapshot {
            user_path: st.user_path.clone(),
            total,
            entries,
        })
    })
}

/// 从文本/TSV 导入用户层。
pub fn lexicon_import_text(
    path: &Path,
    default_weight: u32,
    min_weight: u32,
) -> Result<String, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("读取 {} 失败：{e}\n仅支持 UTF-8 文本。", path.display()))?;
    let parsed = parse_text_entries(&text, default_weight);
    let entries = parsed.entries;
    let valid_lines = parsed.valid_lines;
    let invalid_lines = parsed.invalid_lines;
    commit_user(move |current, engine| {
        let mut user = current.clone();
        let stats = merge_entries(
            &mut user,
            entries,
            ImportOptions {
                default_weight,
                min_weight,
                scheme: engine.scheme(),
            },
            |k, v| engine.base_weight(k, v),
        );
        Ok((
            user,
            format!(
                "导入完成：有效 {} 行（无效 {}）；新增 {}，更新 {}，未变 {}，低权跳过 {}，基础已有跳过 {}。",
                valid_lines,
                invalid_lines,
                stats.added,
                stats.updated,
                stats.unchanged,
                stats.skipped_low,
                stats.skipped_base
            ),
        ))
    })
}

/// 从影子 `ciku.db` 指定表导入用户层（表名为 `None` 时按当前方案自动选择）。
pub fn lexicon_import_db(
    path: &Path,
    table: Option<&str>,
    min_weight: u32,
) -> Result<String, String> {
    let db = SqliteDb::open(path).map_err(|e| format!("打开数据库 {} 失败：{e}", path.display()))?;
    let table_name = match table {
        Some(t) => t.to_string(),
        None => {
            let preferred = STATE
                .with(|s| {
                    s.borrow().as_ref().map(|st| {
                        if st.cfg.scheme.is_wubi() {
                            match st.cfg.dict_file.to_ascii_lowercase().as_str() {
                                "wubi86.yzd" => "wubi86",
                                "xiaohe.yzd" => "xiaohe",
                                "zhengma.yzd" => "郑码",
                                "cangjie.yzd" => "仓颉",
                                "xinshiji.yzd" => "新世纪",
                                "xingyi.yzd" => "形意检字法",
                                "xiandaiwubi.yzd" => "现代五笔",
                                "wubihua.yzd" => "五笔画",
                                _ => "wubi98",
                            }
                        } else {
                            "pinyin"
                        }
                    })
                })
                .unwrap_or("pinyin");
            db.pick_table(preferred)
                .map_err(|e| format!("选择词库表失败：{e}"))?
        }
    };
    let mut entries: Vec<UserEntry> = Vec::new();
    let read = db
        .for_each_entry(&table_name, |k, v, w| {
            entries.push(UserEntry {
                key: k.to_string(),
                value: v.to_string(),
                weight: w,
            });
        })
        .map_err(|e| format!("读取表 {table_name} 失败：{e}"))?;
    let table_label = table_name.clone();
    commit_user(move |current, engine| {
        let mut user = current.clone();
        let stats = merge_entries(
            &mut user,
            entries,
            ImportOptions {
                default_weight: 0,
                min_weight,
                scheme: engine.scheme(),
            },
            |k, v| engine.base_weight(k, v),
        );
        Ok((
            user,
            format!(
                "表 {}：读取 {} 行；新增 {}，更新 {}，未变 {}，低权跳过 {}，基础已有跳过 {}。",
                table_label,
                read,
                stats.added,
                stats.updated,
                stats.unchanged,
                stats.skipped_low,
                stats.skipped_base
            ),
        ))
    })
}

/// 整理用户层（去重、清理无效/低权重条目）。
pub fn lexicon_organize(min_weight: u32) -> Result<String, String> {
    commit_user(move |current, engine| {
        let mut user = current.clone();
        let stats = organize_user(
            &mut user,
            OrganizeOptions {
                min_weight,
                scheme: engine.scheme(),
            },
        );
        Ok((
            user,
            format!(
                "整理完成：{} → {} 条；清理无效 {}，清理低权重 {}，合并重复 {}。",
                stats.before, stats.after, stats.removed_invalid, stats.removed_low, stats.merged
            ),
        ))
    })
}

/// 删除用户层条目。
pub fn lexicon_remove(key: &str, value: &str) -> Result<String, String> {
    let key = key.to_string();
    let value = value.to_string();
    commit_user(move |current, _| {
        let mut user = current.clone();
        if !user.remove(&key, &value) {
            return Err(format!("未找到条目：{key}\t{value}"));
        }
        Ok((user, format!("已删除：{key}\t{value}")))
    })
}

/// 读取完整用户层条目（词库窗口撤销快照使用）。
pub fn lexicon_all_entries() -> Vec<UserEntry> {
    STATE.with(|s| {
        s.borrow()
            .as_ref()
            .map(|st| st.engine.user().entries().to_vec())
            .unwrap_or_default()
    })
}

/// 新增/修改单条用户词（快捷造词、词库窗口新建/编辑）。
pub fn lexicon_upsert(key: &str, value: &str, weight: u32) -> Result<String, String> {
    let key = key.trim().to_string();
    let value = value.trim().to_string();
    if key.is_empty() || value.is_empty() {
        return Err("编码和词语不能为空。".to_string());
    }
    commit_user(move |current, engine| {
        let key = yzime_core::vocab::normalize_key(engine.scheme(), &key);
        if key.is_empty() {
            return Err("编码无效。".to_string());
        }
        let mut user = current.clone();
        let existed = user.get(&key, &value).is_some();
        user.set(&key, &value, weight);
        let msg = if existed {
            format!("已更新：{key}\t{value}\t({weight})")
        } else {
            format!("已添加：{key}\t{value}\t({weight})")
        };
        Ok((user, msg))
    })
}

/// 用撤销快照整体恢复用户层（写盘前自动备份）。
pub fn lexicon_restore_entries(entries: Vec<UserEntry>) -> Result<String, String> {
    commit_user(move |_, _| {
        let mut user = UserDb::new();
        let n = entries.len();
        user.replace_all(entries);
        Ok((user, format!("已撤销并恢复用户词库（{n} 条）。")))
    })
}

/// 清空用户层（写盘前自动备份）。
pub fn lexicon_clear() -> Result<String, String> {
    commit_user(|current, _| {
        let before = current.len();
        let mut user = current.clone();
        user.replace_all(Vec::new());
        Ok((user, format!("已清空用户词库（原有 {before} 条）。")))
    })
}

/// 导出用户层为 TSV 文本。
pub fn lexicon_export(path: &Path) -> Result<String, String> {
    let data = STATE.with(|s| {
        s.borrow()
            .as_ref()
            .map(|st| (st.engine.user().len(), st.engine.user().serialize()))
    });
    let Some((count, data)) = data else {
        return Err("输入法尚未初始化".to_string());
    };
    std::fs::write(path, data).map_err(|e| format!("写入 {} 失败：{e}", path.display()))?;
    Ok(format!("已导出 {count} 条 -> {}", path.display()))
}

/// 把用户层最新快照交给后台线程原子落盘（无变化时跳过）。
fn flush_user() {
    STATE.with(|s| {
        let mut b = s.borrow_mut();
        let Some(st) = b.as_mut() else {
            return;
        };
        if !st.user_dirty {
            return;
        }
        st.user_dirty = false;
        let data = st.engine.user().serialize();
        st.engine.user_mut().clear_dirty();
        st.saver.save(st.user_path.clone(), data);
    });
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
            let out = STATE.with(|s| {
                let b = s.borrow();
                match b.as_ref() {
                    Some(st) if st.cfg.traditional && !st.s2t.is_empty() => st.s2t.convert(&text),
                    _ => text,
                }
            });
            send_unicode(&out);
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
    // 主线程中刷新托盘状态（钩子回调里只置 tray_dirty 标记）
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            st.sync_tray();
        }
    });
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
            .map(|(i, idx)| {
                let v = &st.candidates[idx].value;
                let shown = if st.cfg.traditional && !st.s2t.is_empty() {
                    st.s2t.convert(v)
                } else {
                    v.clone()
                };
                format!("{}.{}", i + 1, shown)
            })
            .collect();
        let sel = st.selected.min(items.len().saturating_sub(1));
        // 编码回改时用 `|` 标示光标位置（光标在末尾时不显示）
        let preedit = if st.caret != st.input.len() {
            let mut s = st.input.clone();
            let pos = st.caret.min(s.len());
            s.insert(pos, '|');
            s
        } else {
            st.input.clone()
        };
        (preedit, items, sel)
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
    candidates.into_iter().find(|d| {
        d.join("Yzime.ini").is_file()
            || d.join("pinyin.yzd").is_file()
            || d.join("wubi98.yzd").is_file()
            || d.join("wubi86.yzd").is_file()
    })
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
            let msg = wide("未找到 Data 目录（需包含 Yzime.ini 或词典 .yzd）。\n请先运行 yzdict 构建词典并放入 Data 目录。");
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
    let dict_path = data_dir.join(&cfg.dict_file);
    let dict = match Dict::open(&dict_path) {
        Ok(d) => d,
        Err(e) => {
            unsafe {
                let msg = wide(&format!("加载词典 {} 失败: {e}", cfg.dict_file));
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
    let user_path = data_dir.join("user.yzu");
    let user = UserDb::load(&user_path);
    let mut engine = Engine::with_user(dict, user, cfg.scheme, cfg.fuzzy);
    let customs = PhraseTable::load(&data_dir.join("customs.txt"));
    let symbols = PhraseTable::load_symbols(&data_dir.join("symbol.txt"));
    let fzm = if cfg.fuzhuma {
        Fzm::load(&data_dir.join("@fzm.txt"))
    } else {
        Fzm::default()
    };
    engine.set_phrase_tables(customs, symbols, fzm);
    if let Ok(d) = Dict::open(&data_dir.join("English.yzd")) {
        engine.set_english_dict(Some(d));
    }
    if let Ok(d) = Dict::open(&data_dir.join("pinyin.yzd")) {
        engine.set_pinyin_dict(Some(d));
    }
    engine.set_z_guide(cfg.z_guide_pinyin);
    let punct = load_punct(&data_dir.join("@punct.txt"));
    let s2t = if cfg.traditional {
        S2t::load(&data_dir.join("@s2t.txt"))
    } else {
        S2t::default()
    };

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

    let (show_tray, show_float) = (cfg.show_tray, cfg.show_float);
    STATE.with(|s| {
        *s.borrow_mut() = Some(AppState {
            engine,
            cfg,
            s2t,
            chinese: true,
            enabled: true,
            composing: false,
            input: String::new(),
            caret: 0,
            english_mode: false,
            punct,
            candidates: Vec::new(),
            page: 0,
            selected: 0,
            lshift_down: false,
            lshift_other: false,
            queue: VecDeque::new(),
            host,
            dirty: false,
            learn: LearnState::default(),
            user_path,
            saver: AsyncSaver::start(),
            user_dirty: false,
            tray_dirty: false,
            data_dir: data_dir.clone(),
            tray_added: false,
            float_added: false,
        });
    });
    unsafe {
        SetTimer(host, TIMER_SAVE, 1000, None);
    }
    let tray_added = if show_tray {
        tray::add(host, true, true);
        true
    } else {
        false
    };
    let float_added = if show_float {
        float::create(host, true, true)
    } else {
        false
    };
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            st.tray_added = tray_added;
            st.float_added = float_added;
        }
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
    tray::remove(host);
    float::destroy();
    // 退出前同步落盘，避免丢失最后一次自学习/调频
    STATE.with(|s| {
        if let Some(st) = s.borrow().as_ref() {
            if st.user_dirty {
                let _ = st.engine.user().save_sync(&st.user_path);
            }
        }
    });
}
