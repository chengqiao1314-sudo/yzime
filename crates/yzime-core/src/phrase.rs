//! 自定义短语与符号表：`key\tvalue[\tcomment]` 文本（UTF-8，可带 BOM）。
//!
//! - 自定义短语（`Data/customs.txt`）：输入与 `key` 完全匹配时显示候选；
//! - 符号表（`Data/symbol.txt`）：输入 `\` + `key` 前缀时显示符号，`comment` 为数字时降序排列。

use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhraseEntry {
    pub value: String,
    pub comment: String,
}

/// 影子自定义短语备注中的位置编号（前 3 位数字，缺省 999）。
/// 位置 `000` 表示输入精确匹配后自动上屏。
pub fn comment_position(comment: &str) -> u32 {
    let digits: String = comment.chars().take_while(|c| c.is_ascii_digit()).take(3).collect();
    if digits.len() == 3 {
        digits.parse::<u32>().unwrap_or(999)
    } else {
        999
    }
}

/// 备注包含 `{}` 时表示模拟按键模式（如 `{Enter}`、`{End}+{Home}{Del}`）。
pub fn comment_is_key_sim(comment: &str) -> bool {
    comment.contains("{}")
}

/// 去掉备注开头的位置数字，返回展示用备注。
pub fn comment_display(comment: &str) -> String {
    let trimmed = comment.trim_start_matches(|c: char| c.is_ascii_digit());
    trimmed.trim().to_string()
}

#[derive(Debug, Default, Clone)]
pub struct PhraseTable {
    /// key 升序
    keys: Vec<String>,
    map: HashMap<String, Vec<PhraseEntry>>,
}

impl PhraseTable {
    pub fn load(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::from_text(&text),
            Err(_) => Self::default(),
        }
    }

    /// 加载符号表（同 key 内按 comment 数字降序）。
    pub fn load_symbols(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::from_symbol_text(&text),
            Err(_) => Self::default(),
        }
    }

    /// 按文件顺序解析。
    pub fn from_text(text: &str) -> Self {
        let mut map: HashMap<String, Vec<PhraseEntry>> = HashMap::new();
        for raw in text.trim_start_matches('\u{feff}').lines() {
            let line = raw.trim_end_matches(['\r', '\n']);
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut parts = line.splitn(3, '\t');
            let Some(key) = parts.next() else { continue };
            let Some(value) = parts.next() else { continue };
            let key = key.trim();
            let value = value.trim();
            if key.is_empty() || value.is_empty() {
                continue;
            }
            let comment = parts.next().unwrap_or("").trim().to_string();
            map.entry(key.to_string())
                .or_default()
                .push(PhraseEntry {
                    value: value.to_string(),
                    comment,
                });
        }
        Self::finish(map)
    }

    /// 符号表：同 key 内按 `comment` 的数字值降序（对应影子 `comment+0 desc`）。
    pub fn from_symbol_text(text: &str) -> Self {
        let mut table = Self::from_text(text);
        for entries in table.map.values_mut() {
            entries.sort_by(|a, b| {
                comment_num(&b.comment)
                    .partial_cmp(&comment_num(&a.comment))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        }
        table
    }

    fn finish(mut map: HashMap<String, Vec<PhraseEntry>>) -> Self {
        let mut keys: Vec<String> = map.keys().cloned().collect();
        keys.sort();
        // 保证每个 key 有值
        for k in &keys {
            map.entry(k.clone()).or_default();
        }
        Self { keys, map }
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// 精确 key 的条目。
    pub fn exact(&self, key: &str) -> &[PhraseEntry] {
        self.map.get(key).map(|v| v.as_slice()).unwrap_or(&[])
    }

    /// 符号查询：优先精确匹配；否则按 key 前缀升序返回所有条目。
    pub fn symbol_lookup(&self, prefix: &str) -> Vec<(String, PhraseEntry)> {
        if prefix.is_empty() {
            return Vec::new();
        }
        let exact = self.exact(prefix);
        if !exact.is_empty() {
            return exact
                .iter()
                .map(|e| (prefix.to_string(), e.clone()))
                .collect();
        }
        let start = self.keys.partition_point(|k| k.as_str() < prefix);
        let mut out = Vec::new();
        for k in &self.keys[start..] {
            if !k.starts_with(prefix) {
                break;
            }
            if let Some(entries) = self.map.get(k) {
                for e in entries {
                    out.push((k.clone(), e.clone()));
                }
            }
        }
        out
    }
}

fn comment_num(s: &str) -> f64 {
    let digits: String = s
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    digits.parse::<f64>().unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn customs_exact() {
        let t = PhraseTable::from_text("sfz\t身份证\nsfz\t身份证号\t001\nmail\tfoo@example.com\n");
        assert_eq!(t.exact("sfz").len(), 2);
        assert_eq!(t.exact("sfz")[0].value, "身份证");
        assert_eq!(t.exact("mail")[0].value, "foo@example.com");
        assert!(t.exact("none").is_empty());
    }

    #[test]
    fn symbols_lookup_and_order() {
        let t = PhraseTable::from_symbol_text("fh\t※\t1\nfh\t→\t9\njt\t←\t2\njt\t→\t5\njt\t↑\t9\n");
        let exact = t.symbol_lookup("fh");
        assert_eq!(exact.len(), 2);
        assert_eq!(exact[0].1.value, "→"); // comment 9 优先
        let prefix = t.symbol_lookup("j");
        assert_eq!(prefix.len(), 3);
        assert_eq!(prefix[0].1.value, "↑");
    }
}
