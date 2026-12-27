//! 候选引擎：把输入编码转换为候选列表。

use std::collections::HashSet;

use yzime_dict::Dict;

use crate::pinyin::{
    expand_fuzzy_keys, jianpin_of_letters, parse_full, parse_shuangpin, Fuzzy, Parsed, Scheme,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateSource {
    /// 编码完全匹配
    Exact,
    /// 编码前缀匹配（含更长词）
    Prefix,
    /// 简拼匹配
    Jianpin,
    /// 单字回退
    Single,
}

#[derive(Debug, Clone)]
pub struct Candidate {
    pub value: String,
    pub key: String,
    pub weight: u32,
    pub source: CandidateSource,
}

#[derive(Debug, Clone)]
pub struct QueryResult {
    pub input: String,
    pub parsed: Option<Parsed>,
    pub candidates: Vec<Candidate>,
}

pub struct Engine {
    dict: Dict,
    scheme: Scheme,
    fuzzy: Fuzzy,
    max_candidates: usize,
}

impl Engine {
    pub fn new(dict: Dict, scheme: Scheme, fuzzy: Fuzzy) -> Self {
        Self {
            dict,
            scheme,
            fuzzy,
            max_candidates: 200,
        }
    }

    pub fn dict(&self) -> &Dict {
        &self.dict
    }

    pub fn scheme(&self) -> Scheme {
        self.scheme
    }

    pub fn set_scheme(&mut self, scheme: Scheme) {
        self.scheme = scheme;
    }

    pub fn fuzzy(&self) -> Fuzzy {
        self.fuzzy
    }

    pub fn set_fuzzy(&mut self, fuzzy: Fuzzy) {
        self.fuzzy = fuzzy;
    }

    pub fn query(&self, input: &str, limit: usize) -> QueryResult {
        let limit = limit.min(self.max_candidates).max(1);
        let normalized = normalize_input(input);
        let mut result = QueryResult {
            input: normalized.clone(),
            parsed: None,
            candidates: Vec::new(),
        };
        if normalized.is_empty() {
            return result;
        }

        let parsed = match self.scheme {
            Scheme::Pinyin => parse_full(&normalized),
            Scheme::Xiaohe => parse_shuangpin(&normalized),
        };
        result.parsed = parsed.clone();

        let mut seen: HashSet<String> = HashSet::new();
        let mut out: Vec<Candidate> = Vec::new();

        if let Some(p) = &parsed {
            let key = p.key_prefix();
            if p.complete {
                // 1. 精确编码优先（同权重按原顺序）
                for i in self.dict.exact_key(&key, limit) {
                    self.push(&mut out, &mut seen, i, CandidateSource::Exact);
                }
                // 2. 更长词（编码前缀）
                self.add_prefix(&mut out, &mut seen, &key, limit * 2, false, true, None);
                // 3. 模糊音变体
                if self.fuzzy.any() {
                    for alt in expand_fuzzy_keys(&p.segments, &self.fuzzy, 32) {
                        if alt == key {
                            continue;
                        }
                        for i in self.dict.exact_key(&alt, limit) {
                            self.push(&mut out, &mut seen, i, CandidateSource::Exact);
                        }
                        self.add_prefix(&mut out, &mut seen, &alt, limit, false, true, None);
                    }
                }
            } else {
                // 末尾不完整音节：同音节数的词优先，再补更长词
                let prefer = Some(p.segments.len());
                self.add_prefix(&mut out, &mut seen, &key, limit * 3, false, false, prefer);
                // 对前面完整音节做模糊音变体
                if self.fuzzy.any() && p.segments.len() > 1 {
                    let partial = p.segments.last().unwrap().clone();
                    let head = &p.segments[..p.segments.len() - 1];
                    for mut alt in expand_fuzzy_keys(head, &self.fuzzy, 16) {
                        alt.push('\'');
                        alt.push_str(&partial);
                        if alt != key {
                            self.add_prefix(&mut out, &mut seen, &alt, limit, false, false, prefer);
                        }
                    }
                }
            }

            // 单字回退
            if out.len() < limit {
                let first = &p.segments[0];
                self.add_prefix(&mut out, &mut seen, first, limit, true, false, None);
            }
        }

        // 简拼：仅在全拼/双拼无法解析时尝试（如 zg、zgrm）
        if parsed.is_none() {
            if let Some(jp) = jianpin_of_letters(&normalized) {
                for i in self.dict.jp_lookup(&jp, limit) {
                    self.push(&mut out, &mut seen, i, CandidateSource::Jianpin);
                }
            }
        }

        out.truncate(limit);
        result.candidates = out;
        result
    }

    fn add_prefix(
        &self,
        out: &mut Vec<Candidate>,
        seen: &mut HashSet<String>,
        prefix: &str,
        limit: usize,
        single_char_only: bool,
        skip_exact: bool,
        prefer_syllables: Option<usize>,
    ) {
        for i in self
            .dict
            .prefix_key_ranked(prefix, limit, single_char_only, prefer_syllables)
        {
            let idx = i as usize;
            if skip_exact && self.dict.entry_key(idx) == prefix {
                continue;
            }
            let source = if single_char_only {
                CandidateSource::Single
            } else {
                CandidateSource::Prefix
            };
            self.push(out, seen, i, source);
        }
    }

    fn push(
        &self,
        out: &mut Vec<Candidate>,
        seen: &mut HashSet<String>,
        idx: u32,
        source: CandidateSource,
    ) {
        let value = self.dict.entry_value(idx as usize);
        if value.is_empty() || seen.contains(value) {
            return;
        }
        seen.insert(value.to_string());
        out.push(Candidate {
            value: value.to_string(),
            key: self.dict.entry_key(idx as usize).to_string(),
            weight: self.dict.entry_weight(idx as usize),
            source,
        });
    }
}

/// 只保留小写字母与 `'`。
pub fn normalize_input(input: &str) -> String {
    input
        .chars()
        .filter(|c| c.is_ascii_alphabetic() || *c == '\'')
        .map(|c| c.to_ascii_lowercase())
        .collect()
}
