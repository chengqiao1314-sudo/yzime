//! 词库导入/整理/导出：把文本/TSV 或影子 `ciku.db` 的条目合并进用户层。
//!
//! 合并策略：同一 `(key, value)` 保留较高权重；基础词典中已有且权重不低于导入值的条目跳过，
//! 不重复写入用户层。整理：清理无效条目、按最低权重过滤、合并重复条目。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::pinyin::{parse_full, parse_shuangpin_layout, Scheme};
use crate::userdb::{UserDb, UserEntry};

#[derive(Debug, Clone, Copy)]
pub struct ImportOptions {
    /// 文本行缺少权重时使用的默认权重
    pub default_weight: u32,
    /// 低于该权重的条目跳过（0 表示不过滤）
    pub min_weight: u32,
    /// 当前输入方案，用于把编码规范化为词库 key（如 `ceshi` → `ce'shi`）
    pub scheme: Scheme,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            default_weight: 5000,
            min_weight: 0,
            scheme: Scheme::Pinyin,
        }
    }
}

/// 把导入的编码规范化为词库 key：
/// 全拼按音节加 `'`（`ceshi` → `ce'shi`），小鹤双拼转全拼 key，五笔保持原样。
pub fn normalize_key(scheme: Scheme, key: &str) -> String {
    let k = key.trim().to_ascii_lowercase();
    if scheme == Scheme::Pinyin {
        return match parse_full(&k) {
            Some(p) if p.complete => p.key_prefix(),
            _ => k,
        };
    }
    if let Some(layout) = scheme.shuangpin_layout() {
        return match parse_shuangpin_layout(&k, layout) {
            Some(p) if p.complete => p.key_prefix(),
            _ => k,
        };
    }
    k
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ImportStats {
    /// 有效条目数
    pub valid: usize,
    /// 无效条目/行数
    pub invalid: usize,
    /// 新增到用户层
    pub added: usize,
    /// 覆盖并提高权重
    pub updated: usize,
    /// 用户层已存在且权重不低于导入值
    pub unchanged: usize,
    /// 低于最低权重阈值跳过
    pub skipped_low: usize,
    /// 基础词典已有且权重不低于导入值，无需写入用户层
    pub skipped_base: usize,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ParsedText {
    pub entries: Vec<UserEntry>,
    pub valid_lines: usize,
    pub invalid_lines: usize,
}

/// 解析词库文本：每行 `key\tvalue[\tweight]` 或 `key=value[=weight]`；
/// 忽略空行与 `#`/`;` 注释；缺少权重时使用 `default_weight`。
pub fn parse_text_entries(text: &str, default_weight: u32) -> ParsedText {
    let mut map: BTreeMap<(String, String), u32> = BTreeMap::new();
    let mut parsed = ParsedText::default();
    for raw in text.trim_start_matches('\u{feff}').lines() {
        let line = raw.trim_end_matches(['\r', '\n']);
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with(';') {
            continue;
        }
        let parts: Vec<&str> = if line.contains('\t') {
            line.split('\t').collect()
        } else if line.contains('=') {
            line.split('=').collect()
        } else {
            Vec::new()
        };
        if parts.len() < 2 {
            parsed.invalid_lines += 1;
            continue;
        }
        let key = parts[0].trim().to_ascii_lowercase();
        let value = parts[1].trim().to_string();
        let key_ok = !key.is_empty() && key.bytes().all(|b| b.is_ascii_lowercase() || b == b'\'');
        let value_ok = !value.is_empty() && !value.chars().any(|c| c.is_control());
        if !key_ok || !value_ok {
            parsed.invalid_lines += 1;
            continue;
        }
        let weight = match parts.get(2) {
            Some(w) if !w.trim().is_empty() => parse_weight(w.trim()).unwrap_or(default_weight),
            _ => default_weight,
        };
        parsed.valid_lines += 1;
        map.entry((key, value))
            .and_modify(|w| {
                if weight > *w {
                    *w = weight;
                }
            })
            .or_insert(weight);
    }
    parsed.entries = map
        .into_iter()
        .map(|((key, value), weight)| UserEntry { key, value, weight })
        .collect();
    parsed
}

fn parse_weight(s: &str) -> Option<u32> {
    let v = s.parse::<i64>().ok()?;
    Some(v.clamp(0, u32::MAX as i64) as u32)
}

/// 合并条目到用户层：同一 `(key, value)` 保留较高权重。
/// `base_weight` 查询基础词典中已有权重（不存在返回 `None`）；
/// 基础词典已有且权重不低于导入值时跳过，避免冗余写入用户层。
pub fn merge_entries<F>(
    user: &mut UserDb,
    entries: impl IntoIterator<Item = UserEntry>,
    opts: ImportOptions,
    base_weight: F,
) -> ImportStats
where
    F: Fn(&str, &str) -> Option<u32>,
{
    let mut stats = ImportStats::default();
    for e in entries {
        let key = normalize_key(opts.scheme, &e.key);
        let value = e.value.trim().to_string();
        let valid = !key.is_empty()
            && !value.is_empty()
            && key.bytes().all(|b| b.is_ascii_lowercase() || b == b'\'')
            && !value.chars().any(|c| c.is_control());
        if !valid {
            stats.invalid += 1;
            continue;
        }
        stats.valid += 1;
        if opts.min_weight > 0 && e.weight < opts.min_weight {
            stats.skipped_low += 1;
            continue;
        }
        match user.get(&key, &value) {
            Some(cur) if e.weight > cur => {
                user.set(&key, &value, e.weight);
                stats.updated += 1;
            }
            Some(_) => stats.unchanged += 1,
            None => {
                if let Some(bw) = base_weight(&key, &value) {
                    if bw >= e.weight {
                        stats.skipped_base += 1;
                        continue;
                    }
                }
                user.set(&key, &value, e.weight);
                stats.added += 1;
            }
        }
    }
    stats
}

#[derive(Debug, Clone, Copy)]
pub struct OrganizeOptions {
    /// 低于该权重的条目移除（0 表示只清理无效/重复，不按权重过滤）
    pub min_weight: u32,
    /// 当前输入方案，用于规范化 key
    pub scheme: Scheme,
}

impl Default for OrganizeOptions {
    fn default() -> Self {
        Self {
            min_weight: 0,
            scheme: Scheme::Pinyin,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct OrganizeStats {
    pub before: usize,
    pub after: usize,
    pub removed_invalid: usize,
    pub removed_low: usize,
    pub merged: usize,
}

/// 整理用户层：规范化 key/value、清理无效条目、按最低权重过滤、合并重复（保留高权重）。
pub fn organize_user(user: &mut UserDb, opts: OrganizeOptions) -> OrganizeStats {
    let before = user.len();
    let mut stats = OrganizeStats {
        before,
        ..Default::default()
    };
    let mut map: BTreeMap<(String, String), u32> = BTreeMap::new();
    for e in user.entries() {
        let key = normalize_key(opts.scheme, &e.key);
        let value = e.value.trim().to_string();
        let valid = !key.is_empty()
            && !value.is_empty()
            && key.bytes().all(|b| b.is_ascii_lowercase() || b == b'\'')
            && !value.chars().any(|c| c.is_control());
        if !valid {
            stats.removed_invalid += 1;
            continue;
        }
        if opts.min_weight > 0 && e.weight < opts.min_weight {
            stats.removed_low += 1;
            continue;
        }
        match map.get_mut(&(key.clone(), value.clone())) {
            Some(w) => {
                if e.weight > *w {
                    *w = e.weight;
                }
                stats.merged += 1;
            }
            None => {
                map.insert((key, value), e.weight);
            }
        }
    }
    let entries: Vec<UserEntry> = map
        .into_iter()
        .map(|((key, value), weight)| UserEntry { key, value, weight })
        .collect();
    stats.after = entries.len();
    user.replace_all(entries);
    stats
}

/// 写盘前备份现有用户词库为 `<path>.bak`；原文件不存在时返回 `Ok(None)`。
pub fn backup_user_file(path: &Path) -> std::io::Result<Option<PathBuf>> {
    if !path.is_file() {
        return Ok(None);
    }
    let mut bak = path.as_os_str().to_os_string();
    bak.push(".bak");
    let bak = PathBuf::from(bak);
    std::fs::copy(path, &bak)?;
    Ok(Some(bak))
}

/// 先备份再原子保存用户词库。
pub fn save_user_with_backup(user: &UserDb, path: &Path) -> std::io::Result<Option<PathBuf>> {
    let bak = backup_user_file(path)?;
    user.save_sync(path)?;
    Ok(bak)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    fn tmp_path(ext: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "yzime_vocab_test_{}_{}.{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed),
            ext
        ));
        p
    }

    #[test]
    fn parse_text_formats_and_invalid() {
        let text = "\u{feff}# 注释\n\nzhong'guo\t中国\t500\nhao\t好\nABC=测试=12\nbad key\t值\t1\nbadline\n\nzhong'guo\t中国\t800\n";
        let parsed = parse_text_entries(text, 5000);
        assert_eq!(parsed.valid_lines, 4);
        assert_eq!(parsed.invalid_lines, 2);
        assert_eq!(parsed.entries.len(), 3);
        assert_eq!(
            parsed
                .entries
                .iter()
                .find(|e| e.key == "zhong'guo")
                .map(|e| e.weight),
            Some(800)
        );
        let hao = parsed.entries.iter().find(|e| e.key == "hao").unwrap();
        assert_eq!(hao.value, "好");
        assert_eq!(hao.weight, 5000);
        let abc = parsed.entries.iter().find(|e| e.key == "abc").unwrap();
        assert_eq!(abc.weight, 12);
    }

    #[test]
    fn merge_keeps_higher_weight_and_skips_base() {
        let mut user = UserDb::new();
        user.set("shi", "是", 1000);
        let entries = vec![
            UserEntry { key: "shi".into(), value: "是".into(), weight: 900 },
            UserEntry { key: "shi".into(), value: "是".into(), weight: 1200 },
            UserEntry { key: "zhong'guo".into(), value: "中国".into(), weight: 500 },
            UserEntry { key: "zhong'guo".into(), value: "中国".into(), weight: 8000 },
            UserEntry { key: "hao".into(), value: "好".into(), weight: 300 },
            UserEntry { key: "hao".into(), value: "好".into(), weight: 6000 },
            UserEntry { key: "low".into(), value: "低".into(), weight: 10 },
        ];
        let stats = merge_entries(
            &mut user,
            entries,
            ImportOptions {
                default_weight: 0,
                min_weight: 100,
                scheme: Scheme::Pinyin,
            },
            |k, v| match (k, v) {
                ("zhong'guo", "中国") => Some(500),
                ("hao", "好") => Some(6000),
                _ => None,
            },
        );
        assert_eq!(stats.valid, 7);
        assert_eq!(stats.updated, 1); // shi 是 1000 -> 1200
        assert_eq!(stats.unchanged, 1); // 900 低于现有
        assert_eq!(stats.added, 1); // 中国 8000 高于基础词典 500
        assert_eq!(stats.skipped_base, 3); // 中国 500、好 300/6000 均不高于基础词典
        assert_eq!(stats.skipped_low, 1);
        assert_eq!(user.get("shi", "是"), Some(1200));
        assert_eq!(user.get("zhong'guo", "中国"), Some(8000));
        assert_eq!(user.get("hao", "好"), None);
        assert_eq!(user.get("low", "低"), None);
    }

    #[test]
    fn organize_filters_and_backup() {
        let mut user = UserDb::new();
        user.set("shi", "是", 100);
        user.set("shi", "时", 5000);
        user.set("abc", "甲", 50);
        let stats = organize_user(
            &mut user,
            OrganizeOptions {
                min_weight: 100,
                scheme: Scheme::Pinyin,
            },
        );
        assert_eq!(stats.before, 3);
        assert_eq!(stats.after, 2);
        assert_eq!(stats.removed_low, 1);
        assert_eq!(user.get("abc", "甲"), None);
        assert_eq!(user.get("shi", "时"), Some(5000));

        // 备份：原文件存在时生成 .bak，内容为旧版本
        let path = tmp_path("yzu");
        std::fs::write(&path, "old\t旧\t1\n").unwrap();
        let bak = save_user_with_backup(&user, &path).unwrap().unwrap();
        assert!(bak.exists());
        assert_eq!(std::fs::read_to_string(&bak).unwrap(), "old\t旧\t1\n");
        let loaded = UserDb::load(&path);
        assert_eq!(loaded.get("shi", "时"), Some(5000));
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&bak);
    }
}
