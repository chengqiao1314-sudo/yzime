//! 简繁转换：加载影子 `@s2t.txt`（`简=繁[ 备选...]`），按最长匹配转换输出文本。

use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Default, Clone)]
pub struct S2t {
    map: HashMap<String, String>,
    max_key_chars: usize,
}

impl S2t {
    /// 加载 `@s2t.txt`；文件不存在时返回空表。
    pub fn load(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::from_text(&text),
            Err(_) => Self::default(),
        }
    }

    pub fn from_text(text: &str) -> Self {
        let mut map = HashMap::new();
        let mut max_key_chars = 0usize;
        for raw in text.trim_start_matches('\u{feff}').lines() {
            let line = raw.trim_end_matches(['\r', '\n']);
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim();
            // 多个繁体备选以空格分隔，取第一个
            let val = v.trim().split_whitespace().next().unwrap_or("");
            if key.is_empty() || val.is_empty() || key == val {
                continue;
            }
            max_key_chars = max_key_chars.max(key.chars().count());
            map.insert(key.to_string(), val.to_string());
        }
        Self { map, max_key_chars }
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// 最长匹配转换；未命中的字符原样保留。
    pub fn convert(&self, text: &str) -> String {
        if self.map.is_empty() || text.is_empty() {
            return text.to_string();
        }
        let chars: Vec<char> = text.chars().collect();
        let mut out = String::with_capacity(text.len());
        let mut i = 0;
        while i < chars.len() {
            let max_l = self.max_key_chars.min(chars.len() - i);
            let mut matched = false;
            for l in (1..=max_l).rev() {
                let key: String = chars[i..i + l].iter().collect();
                if let Some(v) = self.map.get(&key) {
                    out.push_str(v);
                    i += l;
                    matched = true;
                    break;
                }
            }
            if !matched {
                out.push(chars[i]);
                i += 1;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn convert_char_and_phrase() {
        let s = S2t::from_text("中=中\n国=國\n中国=中國\n软=軟\n件=件\n软件=軟件\n码表=碼錶 碼表\n");
        assert_eq!(s.convert("中国"), "中國");
        assert_eq!(s.convert("软件"), "軟件");
        assert_eq!(s.convert("码表"), "碼錶");
        assert_eq!(s.convert("中国软件abc"), "中國軟件abc");
        assert_eq!(s.convert("你好"), "你好");
    }

    #[test]
    fn empty_table_passthrough() {
        let s = S2t::default();
        assert_eq!(s.convert("中国"), "中国");
    }
}
