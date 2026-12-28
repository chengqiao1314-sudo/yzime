//! 配置读取：兼容影子 `Data/Yzime.ini` 的基础键。

use std::path::Path;

use yzime_core::{Fuzzy, Scheme};

pub const DEFAULT_BG: u32 = 0x0044_4444; // COLORREF: 0x00BBGGRR
pub const DEFAULT_TEXT: u32 = 0x00E2_ECEE;
pub const DEFAULT_FOCUS_BG: u32 = 0x0082_E6CA;
pub const DEFAULT_FOCUS_TEXT: u32 = 0x000D_0C07;
pub const DEFAULT_CODE: u32 = 0x007E_E4C9;
pub const DEFAULT_BORDER: u32 = 0x0044_4444;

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
                        match val.to_ascii_lowercase().as_str() {
                            "xhsp" | "xiaohe" | "小鹤" | "小鹤双拼" => {
                                cfg.scheme = Scheme::Xiaohe;
                                cfg.dict_file = "pinyin.yzd".to_string();
                            }
                            "wubi" | "wubi98" | "五笔" | "五笔98" => {
                                cfg.scheme = Scheme::Wubi;
                                cfg.dict_file = "wubi98.yzd".to_string();
                            }
                            "wubi86" | "五笔86" => {
                                cfg.scheme = Scheme::Wubi;
                                cfg.dict_file = "wubi86.yzd".to_string();
                            }
                            _ => {
                                cfg.scheme = Scheme::Pinyin;
                                cfg.dict_file = "pinyin.yzd".to_string();
                            }
                        }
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
                    _ => {}
                },
                _ => {}
            }
        }
        cfg
    }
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
