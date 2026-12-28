//! 辅助码：加载影子 `@fzm.txt`（`字=码`），按影子规则计算候选词辅助码并匹配输入。

use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Default, Clone)]
pub struct Fzm {
    map: HashMap<char, String>,
}

impl Fzm {
    pub fn load(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::from_text(&text),
            Err(_) => Self::default(),
        }
    }

    pub fn from_text(text: &str) -> Self {
        let mut map = HashMap::new();
        for raw in text.trim_start_matches('\u{feff}').lines() {
            let line = raw.trim_end_matches(['\r', '\n']);
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim();
            let val = v.trim().to_ascii_lowercase();
            if key.is_empty() || val.is_empty() {
                continue;
            }
            if let Some(ch) = key.chars().next() {
                map.insert(ch, val);
            }
        }
        Self { map }
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// 候选词的辅助码：
    /// - 单字：取完整码；
    /// - 2~4 字：取每字首码拼接；
    /// - 更长或无码：返回 `None`。
    pub fn code_of(&self, value: &str) -> Option<String> {
        let chars: Vec<char> = value.chars().collect();
        match chars.len() {
            0 => None,
            1 => self.map.get(&chars[0]).cloned(),
            2..=4 => {
                let mut out = String::with_capacity(chars.len());
                for c in &chars {
                    let code = self.map.get(c)?;
                    out.push(code.chars().next()?);
                }
                Some(out)
            }
            _ => None,
        }
    }

    /// 判断候选辅助码是否匹配输入码。
    ///
    /// 与影子一致：多字词按顺序包含输入字母（允许间隔）；单字按前缀匹配。
    pub fn matches(&self, value: &str, query: &str) -> bool {
        let Some(code) = self.code_of(value) else {
            return false;
        };
        let q = query.to_ascii_lowercase();
        if q.is_empty() {
            return true;
        }
        if value.chars().count() == 1 {
            return code.starts_with(&q);
        }
        // 子序列匹配：q 的每个字母按顺序出现在 code 中
        let mut it = code.chars();
        for qc in q.chars() {
            if !it.any(|c| c == qc) {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_and_match() {
        let f = Fzm::from_text("中=ek\n国=guo\n人=ren\n民=min\n好=hz\n");
        assert_eq!(f.code_of("中").as_deref(), Some("ek"));
        assert_eq!(f.code_of("中国").as_deref(), Some("eg"));
        assert_eq!(f.code_of("中国人民").as_deref(), Some("egrm"));
        assert_eq!(f.code_of("中国人民万岁").as_deref(), None);

        assert!(f.matches("中", "e"));
        assert!(f.matches("中", "ek"));
        assert!(!f.matches("中", "k"));
        assert!(f.matches("中国", "eg"));
        assert!(f.matches("中国", "e"));
        assert!(f.matches("中国", "g"));
        assert!(!f.matches("中国", "ge"));
    }
}
