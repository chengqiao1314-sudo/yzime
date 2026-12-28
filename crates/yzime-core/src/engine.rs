//! 候选引擎：把输入编码转换为候选列表。
//!
//! 候选来源 = 只读基础词典（mmap） + 用户层（自学习新词与调频覆盖）。
//! 完整输入时额外给出“音节边界前缀”的较短词候选（`rest_letters > 0`），
//! 选中后保留剩余编码继续组词，用于连续选词与自学习。

use std::collections::HashSet;

use yzime_dict::Dict;

use crate::fzm::Fzm;
use crate::phrase::{comment_is_key_sim, comment_position, PhraseTable};
use crate::pinyin::{
    expand_fuzzy_keys, jianpin_of_letters, parse_full, parse_shuangpin_layout, Fuzzy, Parsed,
    Scheme,
};
use crate::userdb::UserDb;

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
    /// 自定义短语
    Custom,
    /// 符号（`\` 命令）
    Symbol,
    /// 无法解析或无匹配时的原始输入回退（空格/回车原样上屏）
    Raw,
    /// 英文词库候选（`'` 引导的临时英文模式）
    English,
    /// 形码模式下 `z` 引导的临时拼音候选
    ZPinyin,
    /// 自定义短语备注为 `000`：精确匹配后自动上屏
    CustomAuto,
    /// 自定义短语备注含 `{}`：模拟按键
    CustomKey,
}

#[derive(Debug, Clone)]
pub struct Candidate {
    pub value: String,
    pub key: String,
    pub weight: u32,
    pub source: CandidateSource,
    /// 选中该候选后原始编码剩余的字母数（0 表示编码已全部消耗）。
    pub rest_letters: usize,
}

#[derive(Debug, Clone)]
pub struct QueryResult {
    pub input: String,
    pub parsed: Option<Parsed>,
    pub candidates: Vec<Candidate>,
}

fn raw_candidate(input: &str) -> Candidate {
    Candidate {
        value: input.to_string(),
        key: input.to_string(),
        weight: 0,
        source: CandidateSource::Raw,
        rest_letters: 0,
    }
}

/// 合并基础词典与用户层后的条目。
#[derive(Debug, Clone)]
pub struct ExactEntry {
    pub value: String,
    pub key: String,
    pub weight: u32,
}

/// 动态调频选项（对应影子配置 Wordfrequency/decfre/fixedword/Tofirst）。
#[derive(Debug, Clone, Copy, Default)]
pub struct FreqOptions {
    pub tofirst: bool,
    pub fixedword: bool,
    pub decfre: bool,
}

pub struct Engine {
    dict: Dict,
    user: UserDb,
    scheme: Scheme,
    fuzzy: Fuzzy,
    customs: PhraseTable,
    symbols: PhraseTable,
    fzm: Fzm,
    /// 英文词库（`Data/English.yzd`，可选）
    english: Option<Dict>,
    /// 拼音基础词典（形码方案下用于 `z` 引导拼音，可选）
    pinyin_dict: Option<Dict>,
    /// 形码方案是否开启 `z` 引导拼音
    z_guide: bool,
    max_candidates: usize,
}

impl Engine {
    pub fn new(dict: Dict, scheme: Scheme, fuzzy: Fuzzy) -> Self {
        Self::with_user(dict, UserDb::new(), scheme, fuzzy)
    }

    pub fn with_user(dict: Dict, user: UserDb, scheme: Scheme, fuzzy: Fuzzy) -> Self {
        Self {
            dict,
            user,
            scheme,
            fuzzy,
            customs: PhraseTable::default(),
            symbols: PhraseTable::default(),
            fzm: Fzm::default(),
            english: None,
            pinyin_dict: None,
            z_guide: false,
            max_candidates: 200,
        }
    }

    /// 挂载英文词库（不存在则保持 None）。
    pub fn set_english_dict(&mut self, dict: Option<Dict>) {
        self.english = dict;
    }

    /// 挂载形码方案下 `z` 引导拼音所用的拼音词典。
    pub fn set_pinyin_dict(&mut self, dict: Option<Dict>) {
        self.pinyin_dict = dict;
    }

    /// 开关形码方案的 `z` 引导拼音。
    pub fn set_z_guide(&mut self, on: bool) {
        self.z_guide = on;
    }

    /// 英文词库前缀查询：按词频降序返回补全候选。
    pub fn query_english(&self, input: &str, limit: usize) -> Vec<Candidate> {
        let prefix: String = input
            .chars()
            .filter(|c| c.is_ascii_alphabetic())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        if prefix.is_empty() {
            return Vec::new();
        }
        let limit = limit.max(1).min(self.max_candidates);
        let Some(dict) = &self.english else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        // 精确匹配优先（如 ai -> ai），其余按词频降序补全
        let mut push = |i: usize, out: &mut Vec<Candidate>, seen: &mut HashSet<String>| -> bool {
            let word = dict.entry_value(i);
            if word.is_empty() || !seen.insert(word.to_string()) {
                return false;
            }
            out.push(Candidate {
                value: word.to_string(),
                key: dict.entry_key(i).to_string(),
                weight: dict.entry_weight(i),
                source: CandidateSource::English,
                rest_letters: 0,
            });
            true
        };
        for idx in dict.exact_key(&prefix, limit) {
            push(idx as usize, &mut out, &mut seen);
            if out.len() >= limit {
                return out;
            }
        }
        for idx in dict.prefix_key_ranked(&prefix, limit * 2, false, None) {
            push(idx as usize, &mut out, &mut seen);
            if out.len() >= limit {
                break;
            }
        }
        out
    }

    /// 形码 `z` 引导拼音：用拼音词典（+用户层）查询剩余编码。
    fn query_aux_pinyin(&self, dict: &Dict, input: &str, limit: usize) -> Vec<Candidate> {
        let Some(p) = parse_full(input) else {
            return Vec::new();
        };
        let key = p.key_prefix();
        let mut items: Vec<(String, String, u32)> = Vec::new();
        let mut seen: HashSet<(String, String)> = HashSet::new();
        let mut collect = |indices: Vec<u32>, items: &mut Vec<(String, String, u32)>, seen: &mut HashSet<(String, String)>| {
            for idx in indices {
                let i = idx as usize;
                let k = dict.entry_key(i).to_string();
                let v = dict.entry_value(i).to_string();
                if v.is_empty() || !seen.insert((k.clone(), v.clone())) {
                    continue;
                }
                let user_w = self.user.get(&k, &v);
                if user_w == Some(0) {
                    continue;
                }
                let w = user_w.unwrap_or(dict.entry_weight(i));
                items.push((k, v, w));
            }
        };
        if p.complete {
            collect(dict.exact_key(&key, limit * 2), &mut items, &mut seen);
            for e in self.user.for_key(&key) {
                if e.weight > 0 && seen.insert((e.key.clone(), e.value.clone())) {
                    items.push((e.key.clone(), e.value.clone(), e.weight));
                }
            }
        }
        if items.is_empty() {
            collect(
                dict.prefix_key_ranked(&key, limit * 2, false, None),
                &mut items,
                &mut seen,
            );
            for e in self.user.for_prefix(&key) {
                if e.weight > 0 && seen.insert((e.key.clone(), e.value.clone())) {
                    items.push((e.key.clone(), e.value.clone(), e.weight));
                }
            }
        }
        items.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
        items
            .into_iter()
            .take(limit)
            .map(|(k, v, w)| Candidate {
                value: v,
                key: k,
                weight: w,
                source: CandidateSource::ZPinyin,
                rest_letters: 0,
            })
            .collect()
    }

    /// 挂载自定义短语、符号表与辅助码表。
    pub fn set_phrase_tables(&mut self, customs: PhraseTable, symbols: PhraseTable, fzm: Fzm) {
        self.customs = customs;
        self.symbols = symbols;
        self.fzm = fzm;
    }

    pub fn customs(&self) -> &PhraseTable {
        &self.customs
    }

    pub fn symbols(&self) -> &PhraseTable {
        &self.symbols
    }

    pub fn fzm(&self) -> &Fzm {
        &self.fzm
    }

    pub fn dict(&self) -> &Dict {
        &self.dict
    }

    pub fn user(&self) -> &UserDb {
        &self.user
    }

    pub fn user_mut(&mut self) -> &mut UserDb {
        &mut self.user
    }

    /// 整体替换用户层（词库导入/整理后热重载）。
    pub fn replace_user(&mut self, user: UserDb) {
        self.user = user;
    }

    /// 隐藏/删除某个候选（用户层写入权重 0 作为屏蔽标记）。
    pub fn hide_entry(&mut self, key: &str, value: &str) -> bool {
        self.user.set(key, value, 0)
    }

    /// 把某候选置顶（权重设为同编码最高权重 + 1）。
    pub fn promote_entry(&mut self, key: &str, value: &str) -> bool {
        let top = self
            .exact_entries(key, 8)
            .first()
            .map(|e| e.weight)
            .unwrap_or(0);
        self.user.set(key, value, top.saturating_add(1))
    }

    /// 基础词典中某 `(key, value)` 的权重；不存在返回 `None`。
    pub fn base_weight(&self, key: &str, value: &str) -> Option<u32> {
        for i in self.dict.exact_key(key, usize::MAX) {
            if self.dict.entry_value(i as usize) == value {
                return Some(self.dict.entry_weight(i as usize));
            }
        }
        None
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

    /// 热切换词典与方案（保留内存中的用户层）。
    pub fn replace_dict(&mut self, dict: Dict, scheme: Scheme, fuzzy: Fuzzy) {
        self.dict = dict;
        self.scheme = scheme;
        self.fuzzy = fuzzy;
    }

    /// 热重载辅助码表。
    pub fn set_fzm(&mut self, fzm: Fzm) {
        self.fzm = fzm;
    }

    pub fn query(&self, input: &str, limit: usize) -> QueryResult {
        let limit = limit.min(self.max_candidates).max(1);
        let raw = input.trim();

        // `\` 符号/魔法字符串查询
        if let Some(rest) = raw.strip_prefix('\\') {
            let mut result = QueryResult {
                input: raw.to_string(),
                parsed: None,
                candidates: Vec::new(),
            };
            let prefix: String = rest
                .chars()
                .filter(|c| c.is_ascii_alphabetic())
                .map(|c| c.to_ascii_lowercase())
                .collect();
            if !prefix.is_empty() && !self.symbols.is_empty() {
                let mut seen: HashSet<String> = HashSet::new();
                for (i, (key, e)) in self.symbols.symbol_lookup(&prefix).into_iter().enumerate() {
                    if e.value.is_empty() || !seen.insert(e.value.clone()) {
                        continue;
                    }
                    result.candidates.push(Candidate {
                        value: e.value,
                        key: format!("\\{}", key),
                        weight: (1_000_000usize.saturating_sub(i)) as u32,
                        source: CandidateSource::Symbol,
                        rest_letters: 0,
                    });
                    if result.candidates.len() >= limit {
                        break;
                    }
                }
            }
            return result;
        }

        // 辅助码：`拼音\辅助码`（仅拼音类方案）
        let (core_input, fzm_query) = if self.scheme.is_wubi() {
            (raw, None)
        } else {
            split_fzm(raw)
        };
        let fzm_active = fzm_query.is_some() && !self.fzm.is_empty();
        let final_limit = limit;
        let limit = if fzm_active {
            (limit * 4).min(self.max_candidates)
        } else {
            limit
        };
        let normalized = normalize_input(core_input);
        let mut result = QueryResult {
            input: normalized.clone(),
            parsed: None,
            candidates: Vec::new(),
        };
        if normalized.is_empty() {
            return result;
        }

        let parsed = if let Some(layout) = self.scheme.shuangpin_layout() {
            parse_shuangpin_layout(&normalized, layout)
        } else if self.scheme == Scheme::Pinyin {
            parse_full(&normalized)
        } else {
            None
        };
        result.parsed = parsed.clone();

        let letters = normalized
            .bytes()
            .filter(|b| b.is_ascii_alphabetic())
            .count();
        let mut seen: HashSet<String> = HashSet::new();
        let mut out: Vec<Candidate> = Vec::new();

        // 自定义短语：精确匹配原始输入，按备注位置编号排序置于候选最前
        let customs_key = raw.to_ascii_lowercase();
        let mut customs: Vec<_> = self.customs.exact(&customs_key).iter().collect();
        customs.sort_by_key(|e| comment_position(&e.comment));
        for e in customs {
            if e.value.is_empty() || !seen.insert(e.value.clone()) {
                continue;
            }
            let pos = comment_position(&e.comment);
            let source = if comment_is_key_sim(&e.comment) {
                CandidateSource::CustomKey
            } else if pos == 0 {
                CandidateSource::CustomAuto
            } else {
                CandidateSource::Custom
            };
            out.push(Candidate {
                value: e.value.clone(),
                key: customs_key.clone(),
                weight: 1_000_000u32.saturating_sub(pos.min(999)),
                source,
                rest_letters: 0,
            });
            if out.len() >= limit {
                break;
            }
        }

        // 形码方案：精确编码优先，再补编码前缀（更长词）
        if self.scheme.is_wubi() {
            // z 引导临时拼音
            if self.z_guide && normalized.starts_with('z') && normalized.len() > 1 {
                if let Some(pd) = &self.pinyin_dict {
                    let zcands = self.query_aux_pinyin(pd, &normalized[1..], limit);
                    if !zcands.is_empty() {
                        result.candidates = zcands;
                        return result;
                    }
                }
            }
            let code: String = normalized
                .chars()
                .filter(|c| c.is_ascii_alphabetic())
                .collect();
            if !code.is_empty() {
                for e in self.exact_entries(&code, limit) {
                    self.push_entry(&mut out, &mut seen, e, CandidateSource::Exact, 0);
                }
                self.add_prefix_merged(
                    &mut out,
                    &mut seen,
                    &code,
                    limit * 2,
                    false,
                    true,
                    None,
                    "",
                    letters,
                );
            }
            if out.is_empty() && !normalized.is_empty() {
                out.push(raw_candidate(&normalized));
            }
            out.truncate(final_limit);
            result.candidates = out;
            return result;
        }

        if let Some(p) = &parsed {
            let key = p.key_prefix();
            let full_key = key.as_str();
            if p.complete {
                // 1. 精确编码优先（同权重按原顺序）
                for e in self.exact_entries(&key, limit) {
                    let rest = rest_letters_for(full_key, letters, &e.key);
                    self.push_entry(&mut out, &mut seen, e, CandidateSource::Exact, rest);
                }
                // 2. 前缀分词：较短词（音节边界前缀），选中后保留剩余编码继续组词
                let n = p.segments.len();
                if n >= 3 {
                    for k in (2..n).rev() {
                        let pk = p.segments[..k].join("'");
                        let consumed: usize = p.segments[..k].iter().map(|s| s.len()).sum();
                        let rest = letters.saturating_sub(consumed);
                        for e in self.exact_entries(&pk, 8) {
                            self.push_entry(&mut out, &mut seen, e, CandidateSource::Exact, rest);
                        }
                    }
                }
                // 3. 精确输入只保留同编码词条（与影子 Get_jianpin 精确分支一致），
                //    不再追加更长前缀词，避免「de」出现「的的镜盟钗誓」这类长词干扰常用词排序
                // 4. 模糊音变体（同样只取精确编码）
                if self.fuzzy.any() {
                    for alt in expand_fuzzy_keys(&p.segments, &self.fuzzy, 32) {
                        if alt == key {
                            continue;
                        }
                        for e in self.exact_entries(&alt, limit) {
                            let rest = rest_letters_for(full_key, letters, &e.key);
                            self.push_entry(&mut out, &mut seen, e, CandidateSource::Exact, rest);
                        }
                    }
                }
            } else {
                // 末尾不完整音节：同音节数的词优先，再补更长词
                let prefer = Some(p.segments.len());
                self.add_prefix_merged(
                    &mut out,
                    &mut seen,
                    &key,
                    limit * 3,
                    false,
                    false,
                    prefer,
                    full_key,
                    letters,
                );
                // 前缀分词（末尾不完整音节之前）
                let n = p.segments.len();
                if n >= 3 {
                    for k in (2..n).rev() {
                        let pk = p.segments[..k].join("'");
                        let consumed: usize = p.segments[..k].iter().map(|s| s.len()).sum();
                        let rest = letters.saturating_sub(consumed);
                        for e in self.exact_entries(&pk, 8) {
                            self.push_entry(&mut out, &mut seen, e, CandidateSource::Exact, rest);
                        }
                    }
                }
                // 对前面完整音节做模糊音变体
                if self.fuzzy.any() && p.segments.len() > 1 {
                    let partial = p.segments.last().unwrap().clone();
                    let head = &p.segments[..p.segments.len() - 1];
                    for mut alt in expand_fuzzy_keys(head, &self.fuzzy, 16) {
                        alt.push('\'');
                        alt.push_str(&partial);
                        if alt != key {
                            self.add_prefix_merged(
                                &mut out,
                                &mut seen,
                                &alt,
                                limit,
                                false,
                                false,
                                prefer,
                                full_key,
                                letters,
                            );
                        }
                    }
                }
            }

            // 首音节回退：仅当完整输入没有任何精确候选时（如长词未收录），
            // 用首音节前缀给出候选，避免在已有精确词条后再混入大量长词
            if out.is_empty() && p.segments.len() > 1 {
                let first = &p.segments[0];
                self.add_prefix_merged(
                    &mut out,
                    &mut seen,
                    first,
                    limit,
                    true,
                    false,
                    None,
                    full_key,
                    letters,
                );
            }
        }

        // 简拼：仅在全拼/双拼无法解析时尝试（如 zg、zgrm）
        if parsed.is_none() {
            if let Some(jp) = jianpin_of_letters(&normalized) {
                for e in self.jp_entries(&jp, limit) {
                    self.push_entry(&mut out, &mut seen, e, CandidateSource::Jianpin, 0);
                }
            }
        }

        // 辅助码过滤：无匹配时回退为不过滤（与影子一致）
        if fzm_active {
            if let Some(q) = &fzm_query {
                let filtered: Vec<Candidate> = out
                    .iter()
                    .filter(|c| {
                        !matches!(
                            c.source,
                            CandidateSource::Custom | CandidateSource::Symbol
                        ) && self.fzm.matches(&c.value, q)
                    })
                    .cloned()
                    .collect();
                if !filtered.is_empty() {
                    out = filtered;
                }
            }
        }

        // 无法解析（如中英混输的英文单词）或无匹配时回退为原始输入，
        // 保证候选窗不消失且空格/回车可原样上屏。
        if out.is_empty() && !normalized.is_empty() {
            out.push(raw_candidate(&normalized));
        }

        out.truncate(final_limit);
        result.candidates = out;
        result
    }

    /// 合并基础词典与用户层的精确编码条目（权重降序）。
    pub fn exact_entries(&self, key: &str, limit: usize) -> Vec<ExactEntry> {
        if key.is_empty() || limit == 0 {
            return Vec::new();
        }
        let base = self.dict.exact_key(key, limit);
        let mut items: Vec<(ExactEntry, usize)> = Vec::with_capacity(base.len() + 4);
        let mut seen: HashSet<String> = HashSet::new();
        for (order, idx) in base.into_iter().enumerate() {
            let i = idx as usize;
            let value = self.dict.entry_value(i);
            if value.is_empty() || !seen.insert(value.to_string()) {
                continue;
            }
            // 用户层权重 0 表示隐藏/删除该候选；基础词典权重 0 是正常的低频词，保留在末尾
            let user_w = self.user.get(key, value);
            if user_w == Some(0) {
                continue;
            }
            let weight = user_w.unwrap_or(self.dict.entry_weight(i));
            items.push((
                ExactEntry {
                    value: value.to_string(),
                    key: key.to_string(),
                    weight,
                },
                order,
            ));
        }
        let base_len = items.len();
        for e in self.user.for_key(key) {
            if e.weight == 0 || seen.contains(&e.value) {
                continue;
            }
            items.push((
                ExactEntry {
                    value: e.value.clone(),
                    key: e.key.clone(),
                    weight: e.weight,
                },
                base_len,
            ));
        }
        items.sort_by(|a, b| {
            b.0.weight
                .cmp(&a.0.weight)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.0.value.cmp(&b.0.value))
        });
        items.truncate(limit);
        items.into_iter().map(|(e, _)| e).collect()
    }

    fn prefix_entries(
        &self,
        prefix: &str,
        limit: usize,
        single_char_only: bool,
        prefer_syllables: Option<usize>,
    ) -> Vec<ExactEntry> {
        if prefix.is_empty() || limit == 0 {
            return Vec::new();
        }
        let base = self
            .dict
            .prefix_key_ranked(prefix, limit, single_char_only, prefer_syllables);
        let mut items: Vec<(ExactEntry, usize, usize)> = Vec::with_capacity(base.len() + 4);
        let mut seen: HashSet<(String, String)> = HashSet::new();
        for (order, idx) in base.into_iter().enumerate() {
            let i = idx as usize;
            let key = self.dict.entry_key(i);
            let value = self.dict.entry_value(i);
            if value.is_empty() || !seen.insert((key.to_string(), value.to_string())) {
                continue;
            }
            let user_w = self.user.get(key, value);
            if user_w == Some(0) {
                continue;
            }
            let weight = user_w.unwrap_or(self.dict.entry_weight(i));
            let group = match prefer_syllables {
                Some(p) if syllable_count(key) != p => 1,
                _ => 0,
            };
            items.push((
                ExactEntry {
                    value: value.to_string(),
                    key: key.to_string(),
                    weight,
                },
                group,
                order,
            ));
        }
        let base_len = items.len();
        for e in self.user.for_prefix(prefix) {
            if e.weight == 0 {
                continue;
            }
            if single_char_only && e.value.chars().count() != 1 {
                continue;
            }
            if seen.contains(&(e.key.clone(), e.value.clone())) {
                continue;
            }
            let group = match prefer_syllables {
                Some(p) if syllable_count(&e.key) != p => 1,
                _ => 0,
            };
            items.push((
                ExactEntry {
                    value: e.value.clone(),
                    key: e.key.clone(),
                    weight: e.weight,
                },
                group,
                base_len,
            ));
        }
        items.sort_by(|a, b| {
            a.1.cmp(&b.1)
                .then_with(|| b.0.weight.cmp(&a.0.weight))
                .then_with(|| a.2.cmp(&b.2))
                .then_with(|| a.0.value.cmp(&b.0.value))
        });
        items.truncate(limit);
        items.into_iter().map(|(e, _, _)| e).collect()
    }

    fn jp_entries(&self, jp: &str, limit: usize) -> Vec<ExactEntry> {
        if jp.is_empty() || limit == 0 {
            return Vec::new();
        }
        let base = self.dict.jp_lookup(jp, limit);
        let mut items: Vec<(ExactEntry, usize)> = Vec::with_capacity(base.len() + 4);
        let mut seen: HashSet<(String, String)> = HashSet::new();
        for (order, idx) in base.into_iter().enumerate() {
            let i = idx as usize;
            let key = self.dict.entry_key(i);
            let value = self.dict.entry_value(i);
            if value.is_empty() || !seen.insert((key.to_string(), value.to_string())) {
                continue;
            }
            let user_w = self.user.get(key, value);
            if user_w == Some(0) {
                continue;
            }
            let weight = user_w.unwrap_or(self.dict.entry_weight(i));
            items.push((
                ExactEntry {
                    value: value.to_string(),
                    key: key.to_string(),
                    weight,
                },
                order,
            ));
        }
        let base_len = items.len();
        for e in self.user.for_jp(jp) {
            if e.weight == 0 || seen.contains(&(e.key.clone(), e.value.clone())) {
                continue;
            }
            items.push((
                ExactEntry {
                    value: e.value.clone(),
                    key: e.key.clone(),
                    weight: e.weight,
                },
                base_len,
            ));
        }
        items.sort_by(|a, b| {
            b.0.weight
                .cmp(&a.0.weight)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.0.value.cmp(&b.0.value))
        });
        items.truncate(limit);
        items.into_iter().map(|(e, _)| e).collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn add_prefix_merged(
        &self,
        out: &mut Vec<Candidate>,
        seen: &mut HashSet<String>,
        prefix: &str,
        limit: usize,
        single_char_only: bool,
        skip_exact: bool,
        prefer_syllables: Option<usize>,
        full_key: &str,
        letters: usize,
    ) {
        for e in self.prefix_entries(prefix, limit, single_char_only, prefer_syllables) {
            if skip_exact && e.key == prefix {
                continue;
            }
            let source = if single_char_only {
                CandidateSource::Single
            } else {
                CandidateSource::Prefix
            };
            let rest = rest_letters_for(full_key, letters, &e.key);
            self.push_entry(out, seen, e, source, rest);
        }
    }

    fn push_entry(
        &self,
        out: &mut Vec<Candidate>,
        seen: &mut HashSet<String>,
        e: ExactEntry,
        source: CandidateSource,
        rest_letters: usize,
    ) {
        if e.value.is_empty() || !seen.insert(e.value.clone()) {
            return;
        }
        out.push(Candidate {
            value: e.value,
            key: e.key,
            weight: e.weight,
            source,
            rest_letters,
        });
    }

    /// 判断 `(key, value)` 是否已存在于基础词典或用户层。
    pub fn has_entry(&self, key: &str, value: &str) -> bool {
        if self.user.get(key, value).is_some() {
            return true;
        }
        for i in self.dict.exact_key(key, usize::MAX) {
            if self.dict.entry_value(i as usize) == value {
                return true;
            }
        }
        false
    }

    /// 某简拼 jp 下的最大权重（基础词典 + 用户层）。
    pub fn max_weight_for_jp(&self, jp: &str) -> u32 {
        self.jp_entries(jp, 32)
            .first()
            .map(|e| e.weight)
            .unwrap_or(0)
    }

    /// 自学习新词：不存在时以 `max(5000, 同 jp 最大权重 + 1)` 插入用户层。
    /// 返回新词权重；已存在或非法编码返回 `None`。
    pub fn learn(&mut self, key: &str, value: &str) -> Option<u32> {
        if key.is_empty()
            || value.is_empty()
            || !key.bytes().all(|b| b.is_ascii_lowercase() || b == b'\'')
        {
            return None;
        }
        if self.has_entry(key, value) {
            return None;
        }
        let jp = yzime_dict::jp_of_key(key);
        let weight = self.max_weight_for_jp(&jp).saturating_add(1).max(5000);
        self.user.set(key, value, weight);
        Some(weight)
    }

    /// 删除用户层条目（撤销自学习）。
    pub fn remove_user(&mut self, key: &str, value: &str) -> bool {
        self.user.remove(key, value)
    }

    /// 动态调频：选中候选后提升其权重；`decfre` 时同编码其他词权重 -5。
    pub fn adjust_frequency(&mut self, key: &str, value: &str, opts: FreqOptions) {
        let entries = self.exact_entries(key, 500);
        let Some(pos) = entries.iter().position(|e| e.value == value) else {
            return;
        };
        let cur_weight = entries[pos].weight;
        if cur_weight == 0 {
            return;
        }
        let is_single = value.chars().count() == 1;
        if opts.fixedword && is_single {
            return;
        }
        let total = entries.len();
        let rank = pos + 1;
        let top_weight = entries[0].weight;
        let new_weight = if opts.tofirst {
            top_weight.saturating_add(1)
        } else if total == 1 {
            cur_weight.saturating_add(1)
        } else {
            let denom: f64 = if rank < 5 {
                (rank - 1).max(1) as f64
            } else {
                (2.0 * rank as f64 - 6.0) / (rank as f64 - 4.0)
            };
            let w = cur_weight as f64 + 1.0 + (top_weight as f64 - cur_weight as f64) / denom;
            (w.round() as u32).max(cur_weight.saturating_add(1))
        };

        if opts.decfre && !is_single {
            for (i, e) in entries.iter().enumerate() {
                if i == pos || e.weight == 0 {
                    continue;
                }
                let nw = e.weight.saturating_sub(5);
                self.set_effective_weight(&e.key, &e.value, nw);
            }
        }
        self.set_effective_weight(key, value, new_weight);
    }

    /// 写入权重覆盖；若与基础词典权重相同则移除覆盖，保持用户层精简。
    fn set_effective_weight(&mut self, key: &str, value: &str, weight: u32) {
        let base_weight = self
            .dict
            .exact_key(key, usize::MAX)
            .into_iter()
            .find(|&i| self.dict.entry_value(i as usize) == value)
            .map(|i| self.dict.entry_weight(i as usize));
        match base_weight {
            Some(bw) if bw == weight => {
                self.user.remove(key, value);
            }
            _ => {
                self.user.set(key, value, weight);
            }
        }
    }
}

/// 只保留小写字母与 `'`。
pub fn normalize_input(input: &str) -> String {
    input
        .chars()
        .filter(|c| c.is_ascii_alphabetic() || *c == '\'' || *c == ';')
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn syllable_count(key: &str) -> usize {
    key.bytes().filter(|&b| b == b'\'').count() + 1
}

/// 拆分 `拼音\辅助码`：`\` 左侧为拼音输入，右侧（纯字母）为辅助码。
fn split_fzm(raw: &str) -> (&str, Option<String>) {
    if let Some((left, right)) = raw.rsplit_once('\\') {
        if !left.is_empty() && !right.is_empty() && right.bytes().all(|b| b.is_ascii_alphabetic()) {
            return (left, Some(right.to_ascii_lowercase()));
        }
        if !left.is_empty() && right.is_empty() {
            return (left, None);
        }
    }
    (raw, None)
}

/// 候选编码是完整编码的音节边界前缀时，返回剩余字母数；否则为 0。
fn rest_letters_for(full_key: &str, letters: usize, cand_key: &str) -> usize {
    if cand_key.len() < full_key.len()
        && full_key.as_bytes().starts_with(cand_key.as_bytes())
        && full_key.as_bytes()[cand_key.len()] == b'\''
    {
        let consumed = cand_key
            .bytes()
            .filter(|b| b.is_ascii_alphabetic())
            .count();
        letters.saturating_sub(consumed)
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TMP_SEQ: AtomicUsize = AtomicUsize::new(0);

    fn test_engine(data: &str, user: UserDb) -> Engine {
        let mut tmp = std::env::temp_dir();
        tmp.push(format!(
            "yzime_engine_test_{}_{}.yzd",
            std::process::id(),
            TMP_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        yzime_dict::build_from_tsv(Cursor::new(data), &tmp).unwrap();
        let dict = Dict::open(&tmp).unwrap();
        let _ = std::fs::remove_file(&tmp);
        Engine::with_user(dict, user, Scheme::Pinyin, Fuzzy::none())
    }

    #[test]
    fn partial_selection_candidates() {
        let engine = test_engine(
            "zhong'guo\t中国\t500\nzhong'guo'ren'min\t中国人民\t400\nren'min\t人民\t300\nzhong\t中\t100\n",
            UserDb::new(),
        );
        let res = engine.query("zhongguorenmin", 20);
        let first = &res.candidates[0];
        assert_eq!(first.value, "中国人民");
        assert_eq!(first.rest_letters, 0);

        let partial = res
            .candidates
            .iter()
            .find(|c| c.value == "中国")
            .expect("应包含音节前缀词 中国");
        assert_eq!(partial.key, "zhong'guo");
        assert_eq!(partial.rest_letters, 6); // renmin

        // 不完整输入 zhongguor：中国人民(3音节) 优先，同时给出 中国(rest=1)
        let res = engine.query("zhongguor", 20);
        assert_eq!(res.candidates[0].value, "中国人民");
        let partial = res.candidates.iter().find(|c| c.value == "中国").unwrap();
        assert_eq!(partial.rest_letters, 1);
    }

    #[test]
    fn learn_new_phrase_and_query() {
        let mut engine = test_engine(
            "zhong'guo\t中国\t500\nren'min\t人民\t300\nzhong\t中\t100\n",
            UserDb::new(),
        );
        // 未学习前：zhongguorenmin 首选是前缀词 中国（剩余 renmin）
        let res = engine.query("zhongguorenmin", 20);
        assert_eq!(res.candidates[0].value, "中国");
        assert_eq!(res.candidates[0].rest_letters, 6);
        assert!(res.candidates.iter().all(|c| c.value != "中国人民"));

        // 组词自学习
        let w = engine.learn("zhong'guo'ren'min", "中国人民").unwrap();
        assert_eq!(w, 5000); // 无同 jp 条目 → 5000
        assert!(engine.user().is_dirty());

        // 学习后：精确命中，权重最高
        let res = engine.query("zhongguorenmin", 20);
        assert_eq!(res.candidates[0].value, "中国人民");
        assert_eq!(res.candidates[0].key, "zhong'guo'ren'min");
        assert_eq!(res.candidates[0].weight, 5000);

        // 简拼也能查到
        let res = engine.query("zgrm", 20);
        assert!(res.candidates.iter().any(|c| c.value == "中国人民"));

        // 已存在不重复学习
        assert_eq!(engine.learn("zhong'guo'ren'min", "中国人民"), None);

        // 撤销
        assert!(engine.remove_user("zhong'guo'ren'min", "中国人民"));
        let res = engine.query("zhongguorenmin", 20);
        assert!(res.candidates.iter().all(|c| c.value != "中国人民"));
    }

    #[test]
    fn learn_weight_follows_jp_max() {
        let mut engine = test_engine(
            "zhong'guo'ren'ming\t中国人名\t9000\n",
            UserDb::new(),
        );
        let w = engine.learn("zhong'guo'ren'min", "中国人民").unwrap();
        assert_eq!(w, 9001);
        assert_eq!(engine.max_weight_for_jp("z'g'r'm"), 9001);
    }

    #[test]
    fn frequency_adjust() {
        let data = "shi\t是\t1000\nshi\t时\t900\nshi\t事\t500\n";
        let mut engine = test_engine(data, UserDb::new());
        let opts = FreqOptions::default();

        // 第 3 名：denom = max(3-1,1) = 2 → 500 + 1 + (1000-500)/2 = 751
        engine.adjust_frequency("shi", "事", opts);
        assert_eq!(engine.user().get("shi", "事"), Some(751));
        let res = engine.query("shi", 10);
        assert_eq!(res.candidates[2].value, "事");
        assert_eq!(res.candidates[2].weight, 751);

        // 一次到顶
        engine.adjust_frequency(
            "shi",
            "事",
            FreqOptions {
                tofirst: true,
                ..opts
            },
        );
        let res = engine.query("shi", 10);
        assert_eq!(res.candidates[0].value, "事");
        assert_eq!(res.candidates[0].weight, 1001);

        // 字频固定：单字不调频
        let mut engine2 = test_engine(data, UserDb::new());
        engine2.adjust_frequency(
            "shi",
            "时",
            FreqOptions {
                fixedword: true,
                ..opts
            },
        );
        assert_eq!(engine2.user().len(), 0);

        // 重码词降频：选中“中过”(第2名) → 中过 1001；中国 995；忠果 495
        let multi = "zhong'guo\t中国\t1000\nzhong'guo\t中过\t900\nzhong'guo\t忠果\t500\n";
        let mut engine3 = test_engine(multi, UserDb::new());
        engine3.adjust_frequency(
            "zhong'guo",
            "中过",
            FreqOptions {
                decfre: true,
                ..opts
            },
        );
        let res = engine3.query("zhongguo", 10);
        assert_eq!(res.candidates[0].value, "中过");
        assert_eq!(res.candidates[0].weight, 1001);
        assert_eq!(res.candidates[1].value, "中国");
        assert_eq!(res.candidates[1].weight, 995);
        assert_eq!(res.candidates[2].value, "忠果");
        assert_eq!(res.candidates[2].weight, 495);

        // 单候选：权重 +1
        let mut engine4 = test_engine("nihao\t你好\t700\n", UserDb::new());
        engine4.adjust_frequency("nihao", "你好", opts);
        assert_eq!(engine4.user().get("nihao", "你好"), Some(701));
    }

    #[test]
    fn customs_and_symbols() {
        let mut engine = test_engine("zhong'guo\t中国\t500\nzhong\t中\t100\n", UserDb::new());
        engine.set_phrase_tables(
            PhraseTable::from_text("sfz\t身份证\nsfz\t身份证号\t001\n"),
            PhraseTable::from_symbol_text("fh\t※\t1\nfh\t→\t9\njt\t↑\t5\n"),
            Fzm::default(),
        );
        // 自定义短语置顶；备注 001 的位置排在无备注之前
        let res = engine.query("sfz", 10);
        assert_eq!(res.candidates[0].value, "身份证号");
        assert_eq!(res.candidates[0].source, CandidateSource::Custom);
        assert_eq!(res.candidates[1].value, "身份证");
        // 备注 000：自动上屏标记
        let mut engine_auto = test_engine("zhong'guo\t中国\t500\n", UserDb::new());
        engine_auto.set_phrase_tables(
            PhraseTable::from_text("jh\t。\t000上屏句号\n"),
            PhraseTable::default(),
            Fzm::default(),
        );
        let res = engine_auto.query("jh", 10);
        assert_eq!(res.candidates[0].value, "。");
        assert_eq!(res.candidates[0].source, CandidateSource::CustomAuto);
        // 备注含 `{}`：模拟按键
        let mut engine_key = test_engine("zhong'guo\t中国\t500\n", UserDb::new());
        engine_key.set_phrase_tables(
            PhraseTable::from_text("ac\t{Enter}\t000{}回车\n"),
            PhraseTable::default(),
            Fzm::default(),
        );
        let res = engine_key.query("ac", 10);
        assert_eq!(res.candidates[0].source, CandidateSource::CustomKey);
        // 符号命令：精确 key 与前缀
        let res = engine.query("\\fh", 10);
        assert_eq!(res.candidates[0].value, "→");
        assert_eq!(res.candidates[0].source, CandidateSource::Symbol);
        let res = engine.query("\\jt", 10);
        assert_eq!(res.candidates[0].value, "↑");
        let res = engine.query("\\j", 10);
        assert_eq!(res.candidates[0].value, "↑");
        // 不存在的符号不产生候选
        assert!(engine.query("\\zzz", 10).candidates.is_empty());
    }

    #[test]
    fn raw_fallback_for_unparseable_input() {
        let engine = test_engine("ru'shi\t如实\t500\n", UserDb::new());
        // 无法按拼音解析的英文输入（如 rust）回退为原始输入候选，保证候选窗不消失
        let res = engine.query("rust", 10);
        assert_eq!(res.candidates.len(), 1);
        assert_eq!(res.candidates[0].value, "rust");
        assert_eq!(res.candidates[0].source, CandidateSource::Raw);
        assert_eq!(res.candidates[0].rest_letters, 0);
        // 能解析的正常输入不受影响
        let res = engine.query("rushi", 10);
        assert!(res.candidates.iter().any(|c| c.value == "如实"));
        assert!(!res.candidates.iter().any(|c| c.source == CandidateSource::Raw));
    }

    #[test]
    fn single_syllable_exact_order_and_zero_weight() {
        let data = "de\t的\t100\nde\t地\t50\nde\t嘚\t0\nde'di'que'que\t的的的确确\t200\n";
        let engine = test_engine(data, UserDb::new());
        let res = engine.query("de", 20);
        let vals: Vec<&str> = res.candidates.iter().map(|c| c.value.as_str()).collect();
        // 精确按权重降序；基础词典权重 0 的词保留在末尾；单音节不混入更长前缀词
        assert_eq!(vals, vec!["的", "地", "嘚"]);
        // 用户层权重 0 屏蔽基础词条
        let mut user = UserDb::new();
        user.set("de", "地", 0);
        let engine = test_engine(data, user);
        let res = engine.query("de", 20);
        let vals: Vec<&str> = res.candidates.iter().map(|c| c.value.as_str()).collect();
        assert_eq!(vals, vec!["的", "嘚"]);
    }

    #[test]
    fn fzm_filter() {
        let mut engine = test_engine(
            "zhong'guo\t中国\t500\nzhong'guo\t中过\t400\n",
            UserDb::new(),
        );
        engine.set_phrase_tables(
            PhraseTable::default(),
            PhraseTable::default(),
            Fzm::from_text("中=ek\n国=guo\n过=tu\n"),
        );
        let res = engine.query("zhongguo\\eg", 10);
        assert_eq!(res.candidates.len(), 1);
        assert_eq!(res.candidates[0].value, "中国");
        // 单字前缀匹配
        let res = engine.query("zhongguo\\e", 10);
        assert!(res.candidates.iter().any(|c| c.value == "中国"));
        // 另一个词：中过 = e+t
        let res = engine.query("zhongguo\\et", 10);
        assert_eq!(res.candidates.len(), 1);
        assert_eq!(res.candidates[0].value, "中过");
        // 无匹配时回退为不过滤
        let res = engine.query("zhongguo\\zz", 10);
        assert_eq!(res.candidates.len(), 2);
    }

    #[test]
    fn wubi_scheme() {
        let mut tmp = std::env::temp_dir();
        tmp.push(format!(
            "yzime_wubi_test_{}_{}.yzd",
            std::process::id(),
            TMP_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        yzime_dict::build_from_tsv(
            Cursor::new("khkh\t跳跃\t23\nkhkh\t跟踪\t22\nkhk\t跳\t10\n"),
            &tmp,
        )
        .unwrap();
        let dict = Dict::open(&tmp).unwrap();
        let _ = std::fs::remove_file(&tmp);
        let engine = Engine::new(dict, Scheme::Wubi, Fuzzy::none());
        let res = engine.query("khkh", 10);
        assert_eq!(res.candidates[0].value, "跳跃");
        assert_eq!(res.candidates[1].value, "跟踪");
        let res = engine.query("khk", 10);
        assert_eq!(res.candidates[0].value, "跳");
        assert!(res.candidates.iter().any(|c| c.value == "跳跃"));
        assert!(res.parsed.is_none());
    }

    #[test]
    fn user_weight_override_reorders() {
        let mut user = UserDb::new();
        user.set("zhong'guo", "中过", 9999);
        let engine = test_engine("zhong'guo\t中国\t500\nzhong'guo\t中过\t50\n", user);
        let res = engine.query("zhongguo", 10);
        assert_eq!(res.candidates[0].value, "中过");
        assert_eq!(res.candidates[0].weight, 9999);
        assert_eq!(res.candidates[1].value, "中国");
        assert_eq!(res.candidates[1].weight, 500);
    }
}
