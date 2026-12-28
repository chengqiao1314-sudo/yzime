//! 配置读写：兼容影子 `Data/Yzime.ini` 的基础键。

use std::collections::HashSet;
use std::path::Path;

use yzime_core::{Fuzzy, Scheme};

pub const DEFAULT_BG: u32 = 0x0044_4444; // COLORREF: 0x00BBGGRR
pub const DEFAULT_TEXT: u32 = 0x00E2_ECEE;
pub const DEFAULT_FOCUS_BG: u32 = 0x0082_E6CA;
pub const DEFAULT_FOCUS_TEXT: u32 = 0x000D_0C07;
pub const DEFAULT_CODE: u32 = 0x007E_E4C9;
pub const DEFAULT_BORDER: u32 = 0x0044_4444;

/// 输入方案可选项：(配置键, 显示名, 词典文件)。
pub const SCHEME_CHOICES: &[(&str, &str, &str)] = &[
    ("pinyin", "全拼", "pinyin.yzd"),
    ("xhsp", "小鹤双拼", "pinyin.yzd"),
    ("ziranma", "自然码双拼", "pinyin.yzd"),
    ("microsoft", "微软双拼", "pinyin.yzd"),
    ("sogou", "搜狗双拼", "pinyin.yzd"),
    ("jiajia", "加加双拼", "pinyin.yzd"),
    ("abc", "ABC 双拼", "pinyin.yzd"),
    ("xiaoyue", "小月双拼", "pinyin.yzd"),
    ("daniu", "大牛双拼", "pinyin.yzd"),
    ("wubi98", "五笔 98", "wubi98.yzd"),
    ("wubi86", "五笔 86", "wubi86.yzd"),
    ("xiaohejm", "小鹤音形", "xiaohe.yzd"),
    ("zhengma", "郑码", "zhengma.yzd"),
    ("cangjie", "仓颉", "cangjie.yzd"),
    ("xinshiji", "新世纪", "xinshiji.yzd"),
    ("xingyi", "形意检字法", "xingyi.yzd"),
    ("xiandaiwubi", "现代五笔", "xiandaiwubi.yzd"),
    ("wubihua", "五笔画", "wubihua.yzd"),
];

/// 由配置键解析输入方案与词典文件（无法识别时回退全拼）。
pub fn scheme_from_key(key: &str) -> (Scheme, &'static str) {
    match key.trim().to_ascii_lowercase().as_str() {
        "xhsp" | "xiaohe" | "小鹤" | "小鹤双拼" => (Scheme::Xiaohe, "pinyin.yzd"),
        "ziranma" | "自然码" | "自然码双拼" => (Scheme::Ziranma, "pinyin.yzd"),
        "microsoft" | "微软" | "微软双拼" => (Scheme::Microsoft, "pinyin.yzd"),
        "sogou" | "搜狗" | "搜狗双拼" => (Scheme::Sogou, "pinyin.yzd"),
        "jiajia" | "加加" | "加加双拼" => (Scheme::Jiajia, "pinyin.yzd"),
        "abc" | "abc双拼" => (Scheme::Abc, "pinyin.yzd"),
        "xiaoyue" | "小月" | "小月双拼" => (Scheme::Xiaoyue, "pinyin.yzd"),
        "daniu" | "大牛" | "大牛双拼" => (Scheme::Daniu, "pinyin.yzd"),
        "wubi" | "wubi98" | "五笔" | "五笔98" => (Scheme::Wubi, "wubi98.yzd"),
        "wubi86" | "五笔86" => (Scheme::Wubi, "wubi86.yzd"),
        "xiaohejm" | "xiaohexingma" | "小鹤音形" => (Scheme::Wubi, "xiaohe.yzd"),
        "zhengma" | "郑码" => (Scheme::Wubi, "zhengma.yzd"),
        "cangjie" | "仓颉" => (Scheme::Wubi, "cangjie.yzd"),
        "xinshiji" | "新世纪" => (Scheme::Wubi, "xinshiji.yzd"),
        "xingyi" | "形意检字法" => (Scheme::Wubi, "xingyi.yzd"),
        "xiandaiwubi" | "现代五笔" => (Scheme::Wubi, "xiandaiwubi.yzd"),
        "wubihua" | "五笔画" => (Scheme::Wubi, "wubihua.yzd"),
        _ => (Scheme::Pinyin, "pinyin.yzd"),
    }
}

/// 由方案与词典文件得到配置键。
pub fn scheme_key_of(scheme: Scheme, dict_file: &str) -> &'static str {
    match scheme {
        Scheme::Pinyin => "pinyin",
        Scheme::Xiaohe => "xhsp",
        Scheme::Ziranma => "ziranma",
        Scheme::Microsoft => "microsoft",
        Scheme::Sogou => "sogou",
        Scheme::Jiajia => "jiajia",
        Scheme::Abc => "abc",
        Scheme::Xiaoyue => "xiaoyue",
        Scheme::Daniu => "daniu",
        Scheme::Wubi => {
            let f = dict_file.to_ascii_lowercase();
            if f == "wubi86.yzd" {
                "wubi86"
            } else if f == "xiaohe.yzd" {
                "xiaohejm"
            } else if f == "zhengma.yzd" {
                "zhengma"
            } else if f == "cangjie.yzd" {
                "cangjie"
            } else if f == "xinshiji.yzd" {
                "xinshiji"
            } else if f == "xingyi.yzd" {
                "xingyi"
            } else if f == "xiandaiwubi.yzd" {
                "xiandaiwubi"
            } else if f == "wubihua.yzd" {
                "wubihua"
            } else {
                "wubi98"
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    pub scheme: Scheme,
    /// 当前方案对应的词典文件名（位于 Data 目录）
    pub dict_file: String,
    pub page_size: usize,
    pub fuzzy: Fuzzy,
    /// 自学习（组词记忆），对应影子 `Learning`
    pub learning: bool,
    /// 动态调频，对应影子 `Wordfrequency`
    pub wordfrequency: bool,
    /// 重码词降频，对应影子 `decfre`
    pub decfre: bool,
    /// 字频固定（单字不调频），对应影子 `fixedword`
    pub fixedword: bool,
    /// 一次到顶，对应影子 `Tofirst`
    pub tofirst: bool,
    /// 简繁转换输出，对应影子 `Traditional`
    pub traditional: bool,
    /// 辅助码，对应影子 `fuzhuma`
    pub fuzhuma: bool,
    pub font_name: String,
    pub font_size: i32,
    pub bg: u32,
    pub text: u32,
    pub focus_bg: u32,
    pub focus_text: u32,
    pub code_color: u32,
    pub border: u32,
    /// 候选窗左右外边距（逻辑像素）
    pub pad_x: i32,
    /// 候选窗上下外边距（逻辑像素）
    pub pad_y: i32,
    /// 候选之间的水平间距（逻辑像素）
    pub gap: i32,
    /// 选中高亮块相对文字的左右内边距（逻辑像素）
    pub item_pad_x: i32,
    /// 编码行与候选行之间的间距（逻辑像素）
    pub row_gap: i32,
    /// 每行文字上下留白（逻辑像素）
    pub row_pad_y: i32,
    /// 候选窗边框宽度（逻辑像素，0 表示无边框）
    pub border_width: i32,
    /// 显示桌面悬浮状态图标（本项目扩展键 `ShowFloat`）
    pub show_float: bool,
    /// 显示系统托盘图标（本项目扩展键 `ShowTray`）
    pub show_tray: bool,
    /// 形码四码无重码自动上屏（`FourCodeCommit`）
    pub four_code_commit: bool,
    /// 形码 `z` 引导临时拼音（`ZGuidePinyin`）
    pub z_guide_pinyin: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            scheme: Scheme::Pinyin,
            dict_file: "pinyin.yzd".to_string(),
            page_size: 7,
            fuzzy: Fuzzy::none(),
            learning: true,
            wordfrequency: false,
            decfre: false,
            fixedword: false,
            tofirst: false,
            traditional: false,
            fuzhuma: false,
            font_name: "Microsoft YaHei UI".to_string(),
            font_size: 20,
            bg: DEFAULT_BG,
            text: DEFAULT_TEXT,
            focus_bg: DEFAULT_FOCUS_BG,
            focus_text: DEFAULT_FOCUS_TEXT,
            code_color: DEFAULT_CODE,
            border: DEFAULT_BORDER,
            pad_x: 18,
            pad_y: 14,
            gap: 18,
            item_pad_x: 5,
            row_gap: 8,
            row_pad_y: 8,
            border_width: 1,
            show_float: true,
            show_tray: true,
            four_code_commit: false,
            z_guide_pinyin: false,
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> Self {
        let mut cfg = Self::default();
        let Ok(text) = std::fs::read_to_string(path) else {
            return cfg;
        };
        // 去 BOM
        let text = text.trim_start_matches('\u{feff}');
        let mut section = String::new();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].trim().to_ascii_lowercase();
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            match section.as_str() {
                "settings" => match key.as_str() {
                    "inputscheme" => {
                        let (scheme, dict) = scheme_from_key(val);
                        cfg.scheme = scheme;
                        cfg.dict_file = dict.to_string();
                    }
                    "mhy" => {
                        if val.chars().any(|c| c == '1') {
                            cfg.fuzzy = Fuzzy::common();
                        }
                    }
                    "learning" => cfg.learning = parse_bool(val),
                    "wordfrequency" => cfg.wordfrequency = parse_bool(val),
                    "decfre" => cfg.decfre = parse_bool(val),
                    "fixedword" => cfg.fixedword = parse_bool(val),
                    "tofirst" => cfg.tofirst = parse_bool(val),
                    "traditional" => cfg.traditional = parse_bool(val),
                    "fuzhuma" => cfg.fuzhuma = parse_bool(val),
                    "showfloat" => cfg.show_float = parse_bool(val),
                    "showtray" => cfg.show_tray = parse_bool(val),
                    "fourcodecommit" => cfg.four_code_commit = parse_bool(val),
                    "zguidepinyin" => cfg.z_guide_pinyin = parse_bool(val),
                    _ => {}
                },
                "guistyle" => match key.as_str() {
                    "textfont" => {
                        if !val.is_empty() {
                            cfg.font_name = val.to_string();
                        }
                    }
                    "fontsize" => {
                        if let Ok(n) = val.parse::<i32>() {
                            cfg.font_size = n.clamp(10, 48);
                        }
                    }
                    "listnum" => {
                        if let Ok(n) = val.parse::<usize>() {
                            cfg.page_size = n.clamp(1, 9);
                        }
                    }
                    "backgroundcolor" => cfg.bg = parse_color(val, DEFAULT_BG),
                    "textcolor" => cfg.text = parse_color(val, DEFAULT_TEXT),
                    "focusbackcolor" => cfg.focus_bg = parse_color(val, DEFAULT_FOCUS_BG),
                    "focuscolor" => cfg.focus_text = parse_color(val, DEFAULT_FOCUS_TEXT),
                    "codecolor" => cfg.code_color = parse_color(val, DEFAULT_CODE),
                    "bordercolor" => cfg.border = parse_color(val, DEFAULT_BORDER),
                    "padx" => {
                        if let Ok(n) = val.parse::<i32>() {
                            cfg.pad_x = n.clamp(0, 60);
                        }
                    }
                    "pady" => {
                        if let Ok(n) = val.parse::<i32>() {
                            cfg.pad_y = n.clamp(0, 60);
                        }
                    }
                    "gap" => {
                        if let Ok(n) = val.parse::<i32>() {
                            cfg.gap = n.clamp(0, 60);
                        }
                    }
                    "itempadx" => {
                        if let Ok(n) = val.parse::<i32>() {
                            cfg.item_pad_x = n.clamp(0, 30);
                        }
                    }
                    "rowgap" => {
                        if let Ok(n) = val.parse::<i32>() {
                            cfg.row_gap = n.clamp(0, 40);
                        }
                    }
                    "rowpady" => {
                        if let Ok(n) = val.parse::<i32>() {
                            cfg.row_pad_y = n.clamp(0, 40);
                        }
                    }
                    "borderwidth" => {
                        if let Ok(n) = val.parse::<i32>() {
                            cfg.border_width = n.clamp(0, 6);
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        cfg
    }

    /// 当前方案在 `Yzime.ini` 的 `Inputscheme` 取值。
    pub fn scheme_key(&self) -> &'static str {
        scheme_key_of(self.scheme, &self.dict_file)
    }

    /// 写回 `Data/Yzime.ini`：保留文件中的其它段落、键与注释，只就地更新（或补写）本程序管理的键。
    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        let raw = std::fs::read_to_string(path).unwrap_or_default();
        let had_bom = raw.starts_with('\u{feff}');
        let original = raw.trim_start_matches('\u{feff}');
        let newline = if original.contains("\r\n") { "\r\n" } else { "\n" };
        let mhy = if self.fuzzy.any() {
            "1111111111"
        } else {
            "0000000000"
        };
        let updates: [(&str, Vec<(&str, String)>); 2] = [
            (
                "Settings",
                vec![
                    ("Inputscheme", self.scheme_key().to_string()),
                    ("Traditional", bool_ini(self.traditional)),
                    ("fuzhuma", bool_ini(self.fuzhuma)),
                    ("mhy", mhy.to_string()),
                    ("Learning", bool_ini(self.learning)),
                    ("Wordfrequency", bool_ini(self.wordfrequency)),
                    ("decfre", bool_ini(self.decfre)),
                    ("fixedword", bool_ini(self.fixedword)),
                    ("Tofirst", bool_ini(self.tofirst)),
                    ("ShowFloat", bool_ini(self.show_float)),
                    ("ShowTray", bool_ini(self.show_tray)),
                    ("FourCodeCommit", bool_ini(self.four_code_commit)),
                    ("ZGuidePinyin", bool_ini(self.z_guide_pinyin)),
                ],
            ),
            (
                "GuiStyle",
                vec![
                    ("FontSize", self.font_size.to_string()),
                    ("ListNum", self.page_size.to_string()),
                    ("TextFont", self.font_name.clone()),
                    ("BackgroundColor", format_color(self.bg)),
                    ("TextColor", format_color(self.text)),
                    ("FocusBackColor", format_color(self.focus_bg)),
                    ("FocusColor", format_color(self.focus_text)),
                    ("CodeColor", format_color(self.code_color)),
                    ("BorderColor", format_color(self.border)),
                    ("PadX", self.pad_x.to_string()),
                    ("PadY", self.pad_y.to_string()),
                    ("Gap", self.gap.to_string()),
                    ("ItemPadX", self.item_pad_x.to_string()),
                    ("RowGap", self.row_gap.to_string()),
                    ("RowPadY", self.row_pad_y.to_string()),
                    ("BorderWidth", self.border_width.to_string()),
                ],
            ),
        ];

        let mut lines: Vec<String> = original.lines().map(|l| l.to_string()).collect();
        let mut seen: HashSet<(String, String)> = HashSet::new();
        let mut section = String::new();
        for line in lines.iter_mut() {
            let t = line.trim();
            if t.starts_with('[') && t.ends_with(']') {
                section = t[1..t.len() - 1].trim().to_ascii_lowercase();
                continue;
            }
            if t.is_empty() || t.starts_with(';') || t.starts_with('#') {
                continue;
            }
            let Some((k, _)) = t.split_once('=') else {
                continue;
            };
            let key = k.trim().to_ascii_lowercase();
            for (sec, kv) in &updates {
                if section == sec.to_ascii_lowercase() {
                    if let Some((canon, val)) = kv.iter().find(|(ck, _)| ck.to_ascii_lowercase() == key)
                    {
                        *line = format!("{canon}={val}");
                        seen.insert((section.clone(), key.clone()));
                    }
                }
            }
        }

        // 补写文件中缺失的键（写入已有段落末尾；段落不存在则追加）。
        for (sec, kv) in &updates {
            let sec_lower = sec.to_ascii_lowercase();
            let missing: Vec<&(&str, String)> = kv
                .iter()
                .filter(|(k, _)| !seen.contains(&(sec_lower.clone(), k.to_ascii_lowercase())))
                .collect();
            if missing.is_empty() {
                continue;
            }
            let header_idx = lines.iter().position(|l| {
                let t = l.trim();
                t.starts_with('[')
                    && t.ends_with(']')
                    && t[1..t.len() - 1].trim().to_ascii_lowercase() == sec_lower
            });
            match header_idx {
                Some(h) => {
                    let mut end = lines[h + 1..]
                        .iter()
                        .position(|l| {
                            let t = l.trim();
                            t.starts_with('[') && t.ends_with(']')
                        })
                        .map(|p| h + 1 + p)
                        .unwrap_or(lines.len());
                    while end > h + 1 && lines[end - 1].trim().is_empty() {
                        end -= 1;
                    }
                    let insert: Vec<String> =
                        missing.iter().map(|(k, v)| format!("{k}={v}")).collect();
                    lines.splice(end..end, insert);
                }
                None => {
                    if !lines.is_empty()
                        && !lines.last().map(|l| l.trim().is_empty()).unwrap_or(true)
                    {
                        lines.push(String::new());
                    }
                    lines.push(format!("[{sec}]"));
                    for (k, v) in missing {
                        lines.push(format!("{k}={v}"));
                    }
                }
            }
        }

        let mut out = lines.join(newline);
        if !out.is_empty() {
            out.push_str(newline);
        }
        if had_bom {
            out.insert(0, '\u{feff}');
        }
        std::fs::write(path, out)
    }
}

/// Win32 `COLORREF`（0x00BBGGRR）转影子配置的 `RRGGBB` 十六进制。
pub fn format_color(c: u32) -> String {
    let r = c & 0xff;
    let g = (c >> 8) & 0xff;
    let b = (c >> 16) & 0xff;
    format!("{r:02X}{g:02X}{b:02X}")
}

fn bool_ini(b: bool) -> String {
    if b { "1".to_string() } else { "0".to_string() }
}

fn parse_bool(s: &str) -> bool {
    matches!(
        s.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// 影子配置颜色是 `RRGGBB` 十六进制，转成 Win32 `COLORREF`（0x00BBGGRR）。
fn parse_color(s: &str, default: u32) -> u32 {
    let t = s.trim();
    let hex = t
        .strip_prefix("0x")
        .or_else(|| t.strip_prefix("0X"))
        .unwrap_or(t)
        .trim_start_matches('#');
    if hex.len() == 6 {
        if let Ok(v) = u32::from_str_radix(hex, 16) {
            let r = (v >> 16) & 0xff;
            let g = (v >> 8) & 0xff;
            let b = v & 0xff;
            return r | (g << 8) | (b << 16);
        }
    }
    default
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    fn tmp_path() -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "yzime_cfg_test_{}_{}.ini",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        p
    }

    #[test]
    fn defaults_show_icons() {
        let cfg = Config::default();
        assert!(cfg.show_float);
        assert!(cfg.show_tray);
        assert_eq!(cfg.scheme_key(), "pinyin");
    }

    #[test]
    fn save_updates_in_place_and_preserves_others() {
        let path = tmp_path();
        let src = "[DBFile]\r\nmain=Data\\ciku.db\r\n\r\n[GuiStyle]\r\nFontSize=20\r\nTextFont=Microsoft YaHei UI\r\nUnknownKey=abc\r\n\r\n[Settings]\r\nInputscheme=pinyin\r\nLearning=1\r\nCustom=keep\r\n";
        std::fs::write(&path, src).unwrap();
        let mut cfg = Config::load(&path);
        cfg.scheme = Scheme::Wubi;
        cfg.dict_file = "wubi86.yzd".into();
        cfg.font_size = 26;
        cfg.page_size = 5;
        cfg.font_name = "SimSun".into();
        cfg.traditional = true;
        cfg.fuzhuma = true;
        cfg.fuzzy = Fuzzy::common();
        cfg.wordfrequency = true;
        cfg.show_float = false;
        cfg.show_tray = false;
        cfg.pad_x = 12;
        cfg.pad_y = 10;
        cfg.gap = 14;
        cfg.item_pad_x = 4;
        cfg.row_gap = 6;
        cfg.row_pad_y = 4;
        cfg.border_width = 2;
        cfg.bg = 0x0033_2211;
        cfg.border = 0x0066_5544;
        cfg.save_to(&path).unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("main=Data\\ciku.db"));
        assert!(text.contains("UnknownKey=abc"));
        assert!(text.contains("Custom=keep"));
        assert!(text.contains("[DBFile]"));
        // 保留原换行风格
        assert!(text.contains("\r\n"));
        // 已存在的键不重复追加
        assert_eq!(text.matches("Inputscheme=").count(), 1);
        assert_eq!(text.matches("FontSize=").count(), 1);
        // 原本缺失的键被补写
        assert!(text.contains("ListNum=5"));
        assert!(text.contains("ShowFloat=0"));
        assert!(text.contains("ShowTray=0"));

        let back = Config::load(&path);
        assert_eq!(back.scheme, Scheme::Wubi);
        assert_eq!(back.dict_file, "wubi86.yzd");
        assert_eq!(back.font_size, 26);
        assert_eq!(back.page_size, 5);
        assert_eq!(back.font_name, "SimSun");
        assert!(back.traditional);
        assert!(back.fuzhuma);
        assert!(back.fuzzy.any());
        assert!(back.wordfrequency);
        assert!(!back.show_float);
        assert!(!back.show_tray);
        // 未改动的开关保持原值
        assert!(back.learning);
        assert_eq!(back.scheme_key(), "wubi86");
        assert_eq!(back.pad_x, 12);
        assert_eq!(back.pad_y, 10);
        assert_eq!(back.gap, 14);
        assert_eq!(back.item_pad_x, 4);
        assert_eq!(back.row_gap, 6);
        assert_eq!(back.row_pad_y, 4);
        assert_eq!(back.border_width, 2);
        assert_eq!(back.bg, 0x0033_2211);
        assert_eq!(back.border, 0x0066_5544);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn save_creates_sections_when_missing() {
        let path = tmp_path();
        let _ = std::fs::remove_file(&path);
        let mut cfg = Config::default();
        cfg.scheme = Scheme::Xiaohe;
        cfg.show_float = false;
        cfg.save_to(&path).unwrap();
        let back = Config::load(&path);
        assert_eq!(back.scheme, Scheme::Xiaohe);
        assert_eq!(back.dict_file, "pinyin.yzd");
        assert!(!back.show_float);
        assert!(back.show_tray);
        assert_eq!(back.scheme_key(), "xhsp");
        let _ = std::fs::remove_file(&path);
    }
}
