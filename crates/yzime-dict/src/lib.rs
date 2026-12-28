//! 影子输入法兼容词典：`pinyin.yzd` 紧凑只读格式。
//!
//! 布局说明见 `docs/architecture.md` 第 4 节。

pub mod mapped;
pub mod sqlite;

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufRead, BufWriter, Write};
use std::path::Path;

use mapped::MappedFile;

pub const MAGIC: [u8; 4] = *b"YZD1";
pub const VERSION: u32 = 1;
pub const HEADER_LEN: usize = 96;

// Header 偏移
const OFF_MAGIC: usize = 0;
const OFF_VERSION: usize = 4;
const OFF_ENTRY_COUNT: usize = 8;
const OFF_JP_COUNT: usize = 12;
const OFF_RESERVED: usize = 16;
const OFF_KEYS: usize = 24;
const OFF_KEY_BLOB: usize = 32;
const OFF_VALS: usize = 40;
const OFF_VAL_BLOB: usize = 48;
const OFF_WEIGHTS: usize = 56;
const OFF_JP: usize = 64;
const OFF_JP_BLOB: usize = 72;
const OFF_JP_IDX: usize = 80;
const OFF_JP_ENTRIES: usize = 88;

/// 由全拼 key 计算影子格式的简拼 jp：每音节取首字母，用 `'` 连接。
pub fn jp_of_key(key: &str) -> String {
    let mut out = String::new();
    for part in key.split('\'') {
        if let Some(c) = part.chars().next() {
            if !out.is_empty() {
                out.push('\'');
            }
            out.push(c.to_ascii_lowercase());
        }
    }
    out
}

/// 规范化 key：去空白、转小写。
pub fn normalize_key(s: &str) -> String {
    s.trim().chars().map(|c| c.to_ascii_lowercase()).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawEntry {
    pub key: String,
    pub value: String,
    pub weight: u32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct BuildStats {
    pub raw_lines: usize,
    pub entries: usize,
    pub jp_count: usize,
    pub bytes: usize,
}

/// 从影子词库文本构建 `.yzd`。
///
/// 支持两种行格式：
/// - `拼音\t汉字\t权重`（24.01.23 文本）
/// - `拼音=汉字=权重`
pub fn build_from_tsv<R: BufRead>(reader: R, out_path: &Path) -> io::Result<BuildStats> {
    let mut stats = BuildStats::default();
    let mut map: HashMap<(String, String), u32> = HashMap::new();

    for line in reader.lines() {
        let line = line?;
        let line = line.trim_start_matches('\u{feff}');
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = if line.contains('\t') {
            line.split('\t').collect()
        } else if line.contains('=') {
            line.split('=').collect()
        } else {
            continue;
        };
        if parts.len() < 2 {
            continue;
        }
        let key = normalize_key(parts[0]);
        let value = parts[1].trim().to_string();
        if key.is_empty() || value.is_empty() {
            continue;
        }
        if !key.bytes().all(|b| b.is_ascii_lowercase() || b == b'\'') {
            continue;
        }
        // 影子 ciku.db 的部分词频为小数（如 的=365292.835），按四舍五入取整，避免解析失败变成 0
        let weight = parts
            .get(2)
            .and_then(|w| {
                let t = w.trim();
                t.parse::<i64>()
                    .ok()
                    .or_else(|| t.parse::<f64>().ok().map(|f| f.round() as i64))
            })
            .unwrap_or(0)
            .clamp(0, u32::MAX as i64) as u32;
        stats.raw_lines += 1;
        map.entry((key, value))
            .and_modify(|w| {
                if weight > *w {
                    *w = weight;
                }
            })
            .or_insert(weight);
    }

    let mut entries: Vec<RawEntry> = map
        .into_iter()
        .map(|((key, value), weight)| RawEntry { key, value, weight })
        .collect();
    // 按 key 升序；同 key 按权重降序；再按 value 升序保证确定性
    entries.sort_by(|a, b| {
        a.key
            .as_bytes()
            .cmp(b.key.as_bytes())
            .then_with(|| b.weight.cmp(&a.weight))
            .then_with(|| a.value.cmp(&b.value))
    });

    stats.entries = entries.len();

    let n = entries.len();
    let mut keys_off: Vec<u32> = Vec::with_capacity(n + 1);
    let mut key_blob: Vec<u8> = Vec::new();
    let mut vals_off: Vec<u32> = Vec::with_capacity(n + 1);
    let mut val_blob: Vec<u8> = Vec::new();
    let mut weights: Vec<u32> = Vec::with_capacity(n);

    keys_off.push(0);
    vals_off.push(0);
    for e in &entries {
        key_blob.extend_from_slice(e.key.as_bytes());
        keys_off.push(key_blob.len() as u32);
        val_blob.extend_from_slice(e.value.as_bytes());
        vals_off.push(val_blob.len() as u32);
        weights.push(e.weight);
    }

    // jp 索引：按 (jp, weight desc, value asc, idx asc)
    let mut jp_pairs: Vec<(String, u32)> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| (jp_of_key(&e.key), i as u32))
        .collect();
    jp_pairs.sort_by(|a, b| {
        a.0.as_bytes()
            .cmp(b.0.as_bytes())
            .then_with(|| weights[b.1 as usize].cmp(&weights[a.1 as usize]))
            .then_with(|| entries[a.1 as usize].value.cmp(&entries[b.1 as usize].value))
            .then_with(|| a.1.cmp(&b.1))
    });

    let mut jp_off: Vec<u32> = vec![0];
    let mut jp_blob: Vec<u8> = Vec::new();
    let mut jp_idx_off: Vec<u32> = vec![0];
    let mut jp_entries: Vec<u32> = Vec::with_capacity(n);
    let mut cur_jp: Option<&str> = None;
    for (jp, idx) in &jp_pairs {
        if cur_jp != Some(jp.as_str()) {
            if cur_jp.is_some() {
                jp_idx_off.push(jp_entries.len() as u32);
            }
            cur_jp = Some(jp.as_str());
            jp_blob.extend_from_slice(jp.as_bytes());
            jp_off.push(jp_blob.len() as u32);
        }
        jp_entries.push(*idx);
    }
    if cur_jp.is_some() {
        jp_idx_off.push(jp_entries.len() as u32);
    }
    let jp_count = jp_off.len() - 1;
    stats.jp_count = jp_count;

    // 计算各段偏移
    let mut off = HEADER_LEN as u64;
    let mut alloc = |len: usize| -> u64 {
        let cur = off;
        off += len as u64;
        cur
    };
    let keys_off_pos = alloc((n + 1) * 4);
    let key_blob_pos = alloc(key_blob.len());
    let vals_off_pos = alloc((n + 1) * 4);
    let val_blob_pos = alloc(val_blob.len());
    let weights_pos = alloc(n * 4);
    let jp_off_pos = alloc((jp_count + 1) * 4);
    let jp_blob_pos = alloc(jp_blob.len());
    let jp_idx_off_pos = alloc((jp_count + 1) * 4);
    let jp_entries_pos = alloc(jp_entries.len() * 4);

    let mut header = [0u8; HEADER_LEN];
    header[OFF_MAGIC..OFF_MAGIC + 4].copy_from_slice(&MAGIC);
    put_u32(&mut header, OFF_VERSION, VERSION);
    put_u32(&mut header, OFF_ENTRY_COUNT, n as u32);
    put_u32(&mut header, OFF_JP_COUNT, jp_count as u32);
    put_u32(&mut header, OFF_RESERVED, 0);
    put_u64(&mut header, OFF_KEYS, keys_off_pos);
    put_u64(&mut header, OFF_KEY_BLOB, key_blob_pos);
    put_u64(&mut header, OFF_VALS, vals_off_pos);
    put_u64(&mut header, OFF_VAL_BLOB, val_blob_pos);
    put_u64(&mut header, OFF_WEIGHTS, weights_pos);
    put_u64(&mut header, OFF_JP, jp_off_pos);
    put_u64(&mut header, OFF_JP_BLOB, jp_blob_pos);
    put_u64(&mut header, OFF_JP_IDX, jp_idx_off_pos);
    put_u64(&mut header, OFF_JP_ENTRIES, jp_entries_pos);

    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let file = File::create(out_path)?;
    let mut w = BufWriter::with_capacity(1 << 20, file);
    w.write_all(&header)?;
    write_u32s(&mut w, &keys_off)?;
    w.write_all(&key_blob)?;
    write_u32s(&mut w, &vals_off)?;
    w.write_all(&val_blob)?;
    write_u32s(&mut w, &weights)?;
    write_u32s(&mut w, &jp_off)?;
    w.write_all(&jp_blob)?;
    write_u32s(&mut w, &jp_idx_off)?;
    write_u32s(&mut w, &jp_entries)?;
    w.flush()?;
    stats.bytes = off as usize;
    Ok(stats)
}

fn put_u32(buf: &mut [u8], off: usize, v: u32) {
    buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

fn put_u64(buf: &mut [u8], off: usize, v: u64) {
    buf[off..off + 8].copy_from_slice(&v.to_le_bytes());
}

fn write_u32s<W: Write>(w: &mut W, vals: &[u32]) -> io::Result<()> {
    let mut buf = Vec::with_capacity(vals.len() * 4);
    for v in vals {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    w.write_all(&buf)
}

enum Backing {
    Mapped(MappedFile),
    Owned(Vec<u8>),
}

impl Backing {
    fn bytes(&self) -> &[u8] {
        match self {
            Backing::Mapped(m) => m.as_slice(),
            Backing::Owned(v) => v,
        }
    }
}

/// 只读词典视图。
pub struct Dict {
    backing: Backing,
    n: usize,
    jp_count: usize,
    keys_off: usize,
    key_blob: usize,
    vals_off: usize,
    val_blob: usize,
    weights: usize,
    jp_off: usize,
    jp_blob: usize,
    jp_idx_off: usize,
    jp_entries: usize,
}

// 只读 mmap，可跨线程共享
unsafe impl Send for Dict {}
unsafe impl Sync for Dict {}

impl Dict {
    /// mmap 打开词典文件（Windows）。
    pub fn open(path: &Path) -> io::Result<Self> {
        let map = MappedFile::open(path)?;
        let backing = Backing::Mapped(map);
        Self::from_backing(backing)
    }

    /// 从内存字节构造（测试用）。
    pub fn from_bytes(data: Vec<u8>) -> io::Result<Self> {
        Self::from_backing(Backing::Owned(data))
    }

    fn from_backing(backing: Backing) -> io::Result<Self> {
        let bytes = backing.bytes();
        if bytes.len() < HEADER_LEN {
            return Err(invalid("文件过小"));
        }
        if bytes[OFF_MAGIC..OFF_MAGIC + 4] != MAGIC {
            return Err(invalid("magic 不匹配，不是 YZD1 词典"));
        }
        let version = get_u32(bytes, OFF_VERSION);
        if version != VERSION {
            return Err(invalid("不支持的词典版本"));
        }
        let n = get_u32(bytes, OFF_ENTRY_COUNT) as usize;
        let jp_count = get_u32(bytes, OFF_JP_COUNT) as usize;
        let keys_off = get_u64(bytes, OFF_KEYS) as usize;
        let key_blob = get_u64(bytes, OFF_KEY_BLOB) as usize;
        let vals_off = get_u64(bytes, OFF_VALS) as usize;
        let val_blob = get_u64(bytes, OFF_VAL_BLOB) as usize;
        let weights = get_u64(bytes, OFF_WEIGHTS) as usize;
        let jp_off = get_u64(bytes, OFF_JP) as usize;
        let jp_blob = get_u64(bytes, OFF_JP_BLOB) as usize;
        let jp_idx_off = get_u64(bytes, OFF_JP_IDX) as usize;
        let jp_entries = get_u64(bytes, OFF_JP_ENTRIES) as usize;

        let min_len = [
            keys_off + (n + 1) * 4,
            vals_off + (n + 1) * 4,
            weights + n * 4,
            jp_off + (jp_count + 1) * 4,
            jp_idx_off + (jp_count + 1) * 4,
            key_blob,
            val_blob,
            jp_blob,
            jp_entries,
        ]
        .into_iter()
        .max()
        .unwrap_or(0);
        if bytes.len() < min_len {
            return Err(invalid("文件截断"));
        }
        Ok(Self {
            backing,
            n,
            jp_count,
            keys_off,
            key_blob,
            vals_off,
            val_blob,
            weights,
            jp_off,
            jp_blob,
            jp_idx_off,
            jp_entries,
        })
    }

    #[inline]
    fn bytes(&self) -> &[u8] {
        self.backing.bytes()
    }

    pub fn len(&self) -> usize {
        self.n
    }

    pub fn is_empty(&self) -> bool {
        self.n == 0
    }

    pub fn jp_count(&self) -> usize {
        self.jp_count
    }

    #[inline]
    fn u32_at(&self, base: usize, i: usize) -> u32 {
        let off = base + i * 4;
        u32::from_le_bytes(self.bytes()[off..off + 4].try_into().unwrap())
    }

    #[inline]
    pub fn entry_key(&self, i: usize) -> &str {
        let a = self.u32_at(self.keys_off, i) as usize;
        let b = self.u32_at(self.keys_off, i + 1) as usize;
        std::str::from_utf8(&self.bytes()[self.key_blob + a..self.key_blob + b]).unwrap_or("")
    }

    #[inline]
    pub fn entry_value(&self, i: usize) -> &str {
        let a = self.u32_at(self.vals_off, i) as usize;
        let b = self.u32_at(self.vals_off, i + 1) as usize;
        std::str::from_utf8(&self.bytes()[self.val_blob + a..self.val_blob + b]).unwrap_or("")
    }

    #[inline]
    pub fn entry_weight(&self, i: usize) -> u32 {
        self.u32_at(self.weights, i)
    }

    #[inline]
    fn jp_str(&self, i: usize) -> &str {
        let a = self.u32_at(self.jp_off, i) as usize;
        let b = self.u32_at(self.jp_off, i + 1) as usize;
        std::str::from_utf8(&self.bytes()[self.jp_blob + a..self.jp_blob + b]).unwrap_or("")
    }

    /// key 升序表中小于 `key` 的第一个下标。
    fn lower_bound_key(&self, key: &[u8]) -> usize {
        let mut lo = 0usize;
        let mut hi = self.n;
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.entry_key(mid).as_bytes() < key {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }

    /// 精确匹配 key 的条目（按权重降序）。
    pub fn exact_key(&self, key: &str, limit: usize) -> Vec<u32> {
        let lo = self.lower_bound_key(key.as_bytes());
        let mut out = Vec::new();
        let mut i = lo;
        while i < self.n && self.entry_key(i) == key {
            out.push(i as u32);
            if out.len() >= limit {
                break;
            }
            i += 1;
        }
        out
    }

    /// key 前缀匹配，返回权重最高的 `limit` 条。
    pub fn prefix_key(&self, prefix: &str, limit: usize, single_char_only: bool) -> Vec<u32> {
        self.prefix_key_ranked(prefix, limit, single_char_only, None)
    }

    /// key 前缀匹配；`prefer_syllables` 指定时，音节数与输入相同的条目优先返回。
    pub fn prefix_key_ranked(
        &self,
        prefix: &str,
        limit: usize,
        single_char_only: bool,
        prefer_syllables: Option<usize>,
    ) -> Vec<u32> {
        if prefix.is_empty() || limit == 0 {
            return Vec::new();
        }
        let lo = self.lower_bound_key(prefix.as_bytes());
        // 前缀上界：最后一个字节 +1（key 全部是 ASCII 小写字母和 '）
        let mut end = prefix.as_bytes().to_vec();
        if let Some(last) = end.last_mut() {
            if *last < 0x7f {
                *last += 1;
            } else {
                return Vec::new();
            }
        }
        let hi = self.lower_bound_key(&end);
        if lo >= hi {
            return Vec::new();
        }
        use std::cmp::Reverse;
        use std::collections::BinaryHeap;

        fn heap_push(heap: &mut BinaryHeap<Reverse<(u32, usize)>>, limit: usize, w: u32, i: usize) {
            if heap.len() < limit {
                heap.push(Reverse((w, i)));
            } else if let Some(Reverse((min_w, _))) = heap.peek() {
                if w > *min_w {
                    heap.pop();
                    heap.push(Reverse((w, i)));
                }
            }
        }
        fn heap_take(heap: BinaryHeap<Reverse<(u32, usize)>>) -> Vec<u32> {
            let mut kept: Vec<(u32, usize)> = heap.into_iter().map(|Reverse(x)| x).collect();
            kept.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            kept.into_iter().map(|(_, i)| i as u32).collect()
        }

        match prefer_syllables {
            None => {
                let mut heap: BinaryHeap<Reverse<(u32, usize)>> = BinaryHeap::with_capacity(limit + 1);
                for i in lo..hi {
                    if single_char_only && self.entry_value(i).chars().count() != 1 {
                        continue;
                    }
                    heap_push(&mut heap, limit, self.entry_weight(i), i);
                }
                heap_take(heap)
            }
            Some(prefer) => {
                let mut first: BinaryHeap<Reverse<(u32, usize)>> = BinaryHeap::with_capacity(limit + 1);
                let mut rest: BinaryHeap<Reverse<(u32, usize)>> = BinaryHeap::with_capacity(limit + 1);
                for i in lo..hi {
                    if single_char_only && self.entry_value(i).chars().count() != 1 {
                        continue;
                    }
                    let w = self.entry_weight(i);
                    let syl = self.entry_key(i).bytes().filter(|&b| b == b'\'').count() + 1;
                    if syl == prefer {
                        heap_push(&mut first, limit, w, i);
                    } else {
                        heap_push(&mut rest, limit, w, i);
                    }
                }
                let mut out = heap_take(first);
                let rest = heap_take(rest);
                for i in rest {
                    if out.len() >= limit {
                        break;
                    }
                    out.push(i);
                }
                out
            }
        }
    }

    /// 简拼 jp 匹配（已按权重降序）。
    pub fn jp_lookup(&self, jp: &str, limit: usize) -> Vec<u32> {
        let mut lo = 0usize;
        let mut hi = self.jp_count;
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.jp_str(mid).as_bytes() < jp.as_bytes() {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo >= self.jp_count || self.jp_str(lo) != jp {
            return Vec::new();
        }
        let a = self.u32_at(self.jp_idx_off, lo) as usize;
        let b = self.u32_at(self.jp_idx_off, lo + 1) as usize;
        let mut out = Vec::with_capacity((b - a).min(limit));
        for k in a..b {
            out.push(self.u32_at(self.jp_entries, k));
            if out.len() >= limit {
                break;
            }
        }
        out
    }
}

fn get_u32(bytes: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
}

fn get_u64(bytes: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap())
}

fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn jp_format() {
        assert_eq!(jp_of_key("zhong'guo"), "z'g");
        assert_eq!(jp_of_key("zhong"), "z");
        assert_eq!(jp_of_key("a'a"), "a'a");
    }

    #[test]
    fn build_and_query() {
        let data = "a\t啊\t100\na\t阿\t90\nzhong'guo\t中国\t500\nzhong'guo\t中过\t50\nzhong\t中\t300\nzhong\t种\t200\n";
        let mut tmp = std::env::temp_dir();
        tmp.push(format!("yzime_test_{}.yzd", std::process::id()));
        let stats = build_from_tsv(Cursor::new(data), &tmp).unwrap();
        assert_eq!(stats.entries, 6);
        let dict = Dict::open(&tmp).unwrap();
        assert_eq!(dict.len(), 6);

        let exact = dict.exact_key("zhong'guo", 10);
        assert_eq!(exact.len(), 2);
        assert_eq!(dict.entry_value(exact[0] as usize), "中国");

        let prefix = dict.prefix_key("zho", 10, false);
        assert_eq!(prefix.len(), 4);
        assert_eq!(dict.entry_value(prefix[0] as usize), "中国");

        let single = dict.prefix_key("zho", 10, true);
        assert_eq!(single.len(), 2);
        assert_eq!(dict.entry_value(single[0] as usize), "中");

        let jp = dict.jp_lookup("z'g", 10);
        assert_eq!(jp.len(), 2);
        assert_eq!(dict.entry_value(jp[0] as usize), "中国");

        let _ = std::fs::remove_file(tmp);
    }
}
