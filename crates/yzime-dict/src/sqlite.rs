//! 最小只读 SQLite 3 解析器（仅依赖标准库），用于直接读取影子 `ciku.db` 的词库表。
//!
//! 只支持读取普通 rowid 表的全表扫描（sqlite_master 与词库表），
//! 不执行 SQL、不写数据库、不依赖任何第三方库。

use std::io;
use std::path::Path;

use crate::mapped::MappedFile;

const SQLITE_MAGIC: &[u8; 16] = b"SQLite format 3\0";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextEncoding {
    Utf8,
    Utf16Le,
    Utf16Be,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SqlValue {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(usize),
}

#[derive(Debug, Clone)]
pub struct TableInfo {
    pub name: String,
    pub root_page: u32,
    pub columns: Vec<String>,
}

pub struct SqliteDb {
    map: MappedFile,
    page_size: usize,
    usable: usize,
    encoding: TextEncoding,
}

impl SqliteDb {
    pub fn open(path: &Path) -> io::Result<Self> {
        let map = MappedFile::open(path)?;
        let data = map.as_slice();
        if data.len() < 100 || &data[..16] != SQLITE_MAGIC {
            return Err(invalid("不是有效的 SQLite 数据库文件"));
        }
        let raw_page = u16::from_be_bytes([data[16], data[17]]);
        let page_size = if raw_page == 1 { 65536 } else { raw_page as usize };
        if page_size < 512 || !page_size.is_power_of_two() {
            return Err(invalid("SQLite 页大小无效"));
        }
        if data.len() < page_size {
            return Err(invalid("SQLite 文件不完整"));
        }
        let reserved = data[20] as usize;
        if reserved >= page_size {
            return Err(invalid("SQLite 保留区大小无效"));
        }
        let encoding = match u32::from_be_bytes([data[56], data[57], data[58], data[59]]) {
            2 => TextEncoding::Utf16Le,
            3 => TextEncoding::Utf16Be,
            _ => TextEncoding::Utf8,
        };
        Ok(Self {
            map,
            page_size,
            usable: page_size - reserved,
            encoding,
        })
    }

    fn page(&self, page_no: u32) -> io::Result<&[u8]> {
        if page_no == 0 {
            return Err(invalid("无效的页号 0"));
        }
        let start = (page_no as usize - 1)
            .checked_mul(self.page_size)
            .ok_or_else(|| invalid("页偏移溢出"))?;
        let end = start.checked_add(self.page_size).ok_or_else(|| invalid("页偏移溢出"))?;
        self.map
            .as_slice()
            .get(start..end)
            .ok_or_else(|| invalid("页超出文件范围"))
    }

    /// 列出数据库中所有普通表及其列名（解析 `CREATE TABLE` 语句）。
    pub fn tables(&self) -> io::Result<Vec<TableInfo>> {
        let mut out = Vec::new();
        self.scan_table_rows(1, |row| {
            let ty = match row.first() {
                Some(SqlValue::Text(s)) => s.as_str(),
                _ => return Ok(()),
            };
            if ty != "table" {
                return Ok(());
            }
            let name = match row.get(1) {
                Some(SqlValue::Text(s)) => s.clone(),
                _ => return Ok(()),
            };
            if name.starts_with("sqlite_") {
                return Ok(());
            }
            let root_page = match row.get(3) {
                Some(SqlValue::Integer(v)) if *v > 0 => *v as u32,
                _ => return Ok(()),
            };
            let sql = match row.get(4) {
                Some(SqlValue::Text(s)) => s.as_str(),
                _ => "",
            };
            let columns = parse_columns(sql);
            out.push(TableInfo {
                name,
                root_page,
                columns,
            });
            Ok(())
        })?;
        Ok(out)
    }

    pub fn find_table(&self, name: &str) -> io::Result<Option<TableInfo>> {
        Ok(self
            .tables()?
            .into_iter()
            .find(|t| t.name.eq_ignore_ascii_case(name)))
    }

    /// 按偏好顺序选择词库表：优先 `preferred`，其次 `pinyin` / `wubi98` / `wubi86`，否则取第一个表。
    pub fn pick_table(&self, preferred: &str) -> io::Result<String> {
        let tables = self.tables()?;
        let first = tables.first().ok_or_else(|| invalid("数据库中没有表"))?;
        for cand in [preferred, "pinyin", "wubi98", "wubi86"] {
            if let Some(t) = tables.iter().find(|t| t.name.eq_ignore_ascii_case(cand)) {
                return Ok(t.name.clone());
            }
        }
        Ok(first.name.clone())
    }

    /// 遍历指定表的所有行，按列名 `key` / `value` / `weight` 提取词条（缺少 weight 时按 0）。
    /// 返回实际回调的有效条目数。
    pub fn for_each_entry<F>(&self, table: &str, mut f: F) -> io::Result<usize>
    where
        F: FnMut(&str, &str, u32),
    {
        let info = self
            .find_table(table)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("数据库中不存在表 {table}")))?;
        let (key_idx, value_idx, weight_idx) =
            entry_columns(&info.columns, info.name.eq_ignore_ascii_case("pinyin"))?;
        let root_page = info.root_page;
        let mut count = 0usize;
        self.scan_table_rows(root_page, |row| {
            let key = row.get(key_idx).and_then(value_to_string);
            let value = row.get(value_idx).and_then(value_to_string);
            let (Some(key), Some(value)) = (key, value) else {
                return Ok(());
            };
            if key.is_empty() || value.is_empty() {
                return Ok(());
            }
            let weight = weight_idx
                .and_then(|i| row.get(i))
                .and_then(value_to_u32)
                .unwrap_or(0);
            f(&key, &value, weight);
            count += 1;
            Ok(())
        })?;
        Ok(count)
    }

    fn scan_table_rows<F>(&self, root_page: u32, mut f: F) -> io::Result<()>
    where
        F: FnMut(Vec<SqlValue>) -> io::Result<()>,
    {
        let mut stack = vec![root_page];
        let mut visited = 0usize;
        while let Some(page_no) = stack.pop() {
            visited += 1;
            if visited > 1_000_000 {
                return Err(invalid("SQLite 页遍历次数过多"));
            }
            let page = self.page(page_no)?;
            let page = &page[..self.usable.min(page.len())];
            // 第 1 页前 100 字节是数据库文件头，B-Tree 页头从偏移 100 开始；
            // 单元指针偏移仍以整页起始为基准。
            let base = if page_no == 1 { 100usize } else { 0usize };
            let kind = *page.get(base).ok_or_else(|| invalid("SQLite 页头越界"))?;
            let cell_count = be_u16(page, base + 3)? as usize;
            let header_size = match kind {
                0x0D => base + 8,
                0x05 => base + 12,
                _ => return Err(invalid("不是表 B-Tree 页")),
            };
            if kind == 0x05 {
                // 内部页：先收集所有子页，逆序入栈以保持从左到右顺序
                let mut children = Vec::with_capacity(cell_count + 1);
                for i in 0..cell_count {
                    let cell_off = be_u16(page, header_size + i * 2)? as usize;
                    children.push(be_u32(page, cell_off)?);
                }
                children.push(be_u32(page, base + 8)?);
                for c in children.into_iter().rev() {
                    if c != 0 {
                        stack.push(c);
                    }
                }
                continue;
            }
            for i in 0..cell_count {
                let cell_off = be_u16(page, header_size + i * 2)? as usize;
                let mut pos = cell_off;
                let payload_size = read_varint(page, &mut pos)? as usize;
                let _rowid = read_varint(page, &mut pos)?;
                let payload = self.read_payload(page, pos, payload_size)?;
                let values = self.parse_record(&payload)?;
                f(values)?;
            }
        }
        Ok(())
    }

    fn local_payload_size(&self, payload_size: usize) -> usize {
        let max_local = self.usable.saturating_sub(35);
        if payload_size <= max_local {
            return payload_size;
        }
        let min_local = ((self.usable.saturating_sub(12)) * 32 / 255).saturating_sub(23);
        let k = min_local + ((payload_size - min_local) % (self.usable.saturating_sub(4).max(1)));
        if k <= max_local {
            k
        } else {
            min_local
        }
    }

    fn read_payload(&self, page: &[u8], pos: usize, payload_size: usize) -> io::Result<Vec<u8>> {
        let local = self.local_payload_size(payload_size);
        let end = pos.checked_add(local).ok_or_else(|| invalid("SQLite 单元越界"))?;
        if end > page.len() {
            return Err(invalid("SQLite 单元超出页范围"));
        }
        let mut out = Vec::with_capacity(payload_size);
        out.extend_from_slice(&page[pos..end]);
        if local < payload_size {
            let mut next = be_u32(page, end)?;
            let mut guard = 0usize;
            while out.len() < payload_size {
                guard += 1;
                if guard > 1_000_000 {
                    return Err(invalid("SQLite 溢出页链过长"));
                }
                if next == 0 {
                    return Err(invalid("SQLite 溢出页缺失"));
                }
                let p = self.page(next)?;
                let p = &p[..self.usable.min(p.len())];
                next = be_u32(p, 0)?;
                let take = (payload_size - out.len()).min(self.usable.saturating_sub(4));
                if take == 0 {
                    return Err(invalid("SQLite 溢出页为空"));
                }
                let avail = p
                    .get(4..4 + take)
                    .ok_or_else(|| invalid("SQLite 溢出页越界"))?;
                out.extend_from_slice(avail);
            }
        }
        Ok(out)
    }

    fn parse_record(&self, payload: &[u8]) -> io::Result<Vec<SqlValue>> {
        let mut pos = 0usize;
        let header_size = read_varint(payload, &mut pos)? as usize;
        if header_size < pos || header_size > payload.len() {
            return Err(invalid("SQLite 记录头无效"));
        }
        let mut serials = Vec::new();
        while pos < header_size {
            serials.push(read_varint(payload, &mut pos)?);
        }
        let mut body = header_size;
        let mut values = Vec::with_capacity(serials.len());
        for st in serials {
            let val = match st {
                0 => SqlValue::Null,
                1 => {
                    let b = take_slice(payload, body, 1)?;
                    body += 1;
                    SqlValue::Integer(b[0] as i8 as i64)
                }
                2 => {
                    let b = take_slice(payload, body, 2)?;
                    body += 2;
                    SqlValue::Integer(i16::from_be_bytes([b[0], b[1]]) as i64)
                }
                3 => {
                    let b = take_slice(payload, body, 3)?;
                    body += 3;
                    let mut v = ((b[0] as i64) << 16) | ((b[1] as i64) << 8) | b[2] as i64;
                    if v & (1 << 23) != 0 {
                        v |= !((1i64 << 24) - 1);
                    }
                    SqlValue::Integer(v)
                }
                4 => {
                    let b = take_slice(payload, body, 4)?;
                    body += 4;
                    SqlValue::Integer(i32::from_be_bytes([b[0], b[1], b[2], b[3]]) as i64)
                }
                5 => {
                    let b = take_slice(payload, body, 6)?;
                    body += 6;
                    let mut v = 0i64;
                    for &byte in b {
                        v = (v << 8) | byte as i64;
                    }
                    if v & (1 << 47) != 0 {
                        v |= !((1i64 << 48) - 1);
                    }
                    SqlValue::Integer(v)
                }
                6 => {
                    let b = take_slice(payload, body, 8)?;
                    body += 8;
                    let mut arr = [0u8; 8];
                    arr.copy_from_slice(b);
                    SqlValue::Integer(i64::from_be_bytes(arr))
                }
                7 => {
                    let b = take_slice(payload, body, 8)?;
                    body += 8;
                    let mut arr = [0u8; 8];
                    arr.copy_from_slice(b);
                    SqlValue::Real(f64::from_be_bytes(arr))
                }
                8 => SqlValue::Integer(0),
                9 => SqlValue::Integer(1),
                10 | 11 => return Err(invalid("SQLite 保留序列类型")),
                n => {
                    let len = if n % 2 == 0 {
                        ((n - 12) / 2) as usize
                    } else {
                        ((n - 13) / 2) as usize
                    };
                    let b = take_slice(payload, body, len)?;
                    body += len;
                    if n % 2 == 0 {
                        SqlValue::Blob(len)
                    } else {
                        SqlValue::Text(self.decode_text(b))
                    }
                }
            };
            values.push(val);
        }
        Ok(values)
    }

    fn decode_text(&self, bytes: &[u8]) -> String {
        match self.encoding {
            TextEncoding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
            TextEncoding::Utf16Le => {
                let units: Vec<u16> = bytes
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                String::from_utf16_lossy(&units)
            }
            TextEncoding::Utf16Be => {
                let units: Vec<u16> = bytes
                    .chunks_exact(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect();
                String::from_utf16_lossy(&units)
            }
        }
    }
}

fn entry_columns(
    columns: &[String],
    is_pinyin: bool,
) -> io::Result<(usize, usize, Option<usize>)> {
    if columns.is_empty() {
        return Ok(if is_pinyin {
            (1, 2, Some(3))
        } else {
            (0, 1, Some(2))
        });
    }
    let find = |n: &str| columns.iter().position(|c| c.eq_ignore_ascii_case(n));
    if let (Some(k), Some(v)) = (find("key"), find("value")) {
        return Ok((k, v, find("weight")));
    }
    // 无 key/value 列名时按位置回退：pinyin 表为 (jp, key, value, weight)，其余为 (key, value, weight)
    if is_pinyin && columns.len() >= 3 {
        Ok((1, 2, if columns.len() > 3 { Some(3) } else { None }))
    } else if columns.len() >= 2 {
        Ok((0, 1, if columns.len() > 2 { Some(2) } else { None }))
    } else {
        Err(invalid("词库表缺少 key/value 列"))
    }
}

fn value_to_string(v: &SqlValue) -> Option<String> {
    match v {
        SqlValue::Text(s) => Some(s.clone()),
        SqlValue::Integer(i) => Some(i.to_string()),
        _ => None,
    }
}

fn value_to_u32(v: &SqlValue) -> Option<u32> {
    match v {
        SqlValue::Integer(i) => Some((*i).clamp(0, u32::MAX as i64) as u32),
        SqlValue::Real(f) => Some((*f).round().clamp(0.0, u32::MAX as f64) as u32),
        SqlValue::Text(s) => {
            let t = s.trim();
            t.parse::<i64>()
                .ok()
                .map(|i| i.clamp(0, u32::MAX as i64) as u32)
                .or_else(|| {
                    t.parse::<f64>()
                        .ok()
                        .map(|f| f.round().clamp(0.0, u32::MAX as f64) as u32)
                })
        }
        _ => None,
    }
}

fn invalid(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

fn be_u16(data: &[u8], off: usize) -> io::Result<u16> {
    let end = off.checked_add(2).ok_or_else(|| invalid("SQLite 读取越界"))?;
    let b = data.get(off..end).ok_or_else(|| invalid("SQLite 读取越界"))?;
    Ok(u16::from_be_bytes([b[0], b[1]]))
}

fn be_u32(data: &[u8], off: usize) -> io::Result<u32> {
    let end = off.checked_add(4).ok_or_else(|| invalid("SQLite 读取越界"))?;
    let b = data.get(off..end).ok_or_else(|| invalid("SQLite 读取越界"))?;
    Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn take_slice(data: &[u8], off: usize, len: usize) -> io::Result<&[u8]> {
    let end = off.checked_add(len).ok_or_else(|| invalid("SQLite 读取越界"))?;
    data.get(off..end).ok_or_else(|| invalid("SQLite 记录体越界"))
}

fn read_varint(data: &[u8], pos: &mut usize) -> io::Result<u64> {
    let mut v: u64 = 0;
    for _ in 0..8 {
        let b = *data.get(*pos).ok_or_else(|| invalid("SQLite varint 越界"))?;
        *pos += 1;
        v = (v << 7) | (b & 0x7f) as u64;
        if b & 0x80 == 0 {
            return Ok(v);
        }
    }
    let b = *data.get(*pos).ok_or_else(|| invalid("SQLite varint 越界"))?;
    *pos += 1;
    Ok((v << 8) | b as u64)
}

/// 从 `CREATE TABLE` 语句解析列名（忽略主键/唯一等表级约束）。
fn parse_columns(sql: &str) -> Vec<String> {
    let Some(open) = sql.find('(') else {
        return Vec::new();
    };
    let bytes = sql.as_bytes();
    let mut parts: Vec<&str> = Vec::new();
    let mut depth = 1i32;
    let mut start = open + 1;
    let mut i = open + 1;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                if q != b']' && i + 1 < bytes.len() && bytes[i + 1] == q {
                    i += 2;
                    continue;
                }
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'\'' | b'"' | b'`' => quote = Some(b),
            b'[' => quote = Some(b']'),
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    parts.push(&sql[start..i]);
                    break;
                }
            }
            b',' if depth == 1 => {
                parts.push(&sql[start..i]);
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    parts.iter().filter_map(|p| first_identifier(p)).collect()
}

fn first_identifier(def: &str) -> Option<String> {
    let t = def.trim();
    if t.is_empty() {
        return None;
    }
    let upper = t.to_ascii_uppercase();
    for kw in ["PRIMARY", "UNIQUE", "CHECK", "FOREIGN", "CONSTRAINT"] {
        if let Some(rest) = upper.strip_prefix(kw) {
            let boundary = rest.chars().next().map_or(true, |c| c.is_whitespace() || c == '(');
            if boundary {
                return None;
            }
        }
    }
    let mut chars = t.chars();
    let first = chars.next()?;
    let name = if first == '"' || first == '\'' || first == '`' {
        let mut out = String::new();
        let mut it = chars.peekable();
        while let Some(c) = it.next() {
            if c == first {
                if it.peek() == Some(&first) {
                    out.push(first);
                    it.next();
                    continue;
                }
                break;
            }
            out.push(c);
        }
        out
    } else if first == '[' {
        t[1..].split(']').next().unwrap_or("").to_string()
    } else {
        t.split(|c: char| c.is_whitespace() || c == '(')
            .next()
            .unwrap_or("")
            .to_string()
    };
    let name = name.trim().to_ascii_lowercase();
    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);

    fn tmp_path() -> std::path::PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "yzime_sqlite_test_{}_{}.db",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        p
    }

    fn put_varint(mut v: u64, out: &mut Vec<u8>) {
        let mut buf = [0u8; 9];
        let mut n = 0;
        while v > 0 {
            buf[n] = (v & 0x7f) as u8;
            v >>= 7;
            n += 1;
        }
        if n == 0 {
            out.push(0);
            return;
        }
        for i in (0..n).rev() {
            out.push(if i == 0 { buf[i] } else { buf[i] | 0x80 });
        }
    }

    fn record(values: &[SqlValue]) -> Vec<u8> {
        let mut types = Vec::new();
        let mut body = Vec::new();
        for v in values {
            match v {
                SqlValue::Null => types.push(0u64),
                SqlValue::Integer(i) => {
                    types.push(6);
                    body.extend_from_slice(&i.to_be_bytes());
                }
                SqlValue::Text(s) => {
                    types.push(13 + 2 * s.len() as u64);
                    body.extend_from_slice(s.as_bytes());
                }
                _ => types.push(0),
            }
        }
        let mut header_types = Vec::new();
        for t in &types {
            put_varint(*t, &mut header_types);
        }
        let header_len = header_types.len() + 1;
        assert!(header_len < 128);
        let mut out = Vec::new();
        out.push(header_len as u8);
        out.extend_from_slice(&header_types);
        out.extend_from_slice(&body);
        out
    }

    fn leaf_page(rows: &[(u64, Vec<u8>)], page_size: usize, base: usize) -> Vec<u8> {
        let mut cells: Vec<Vec<u8>> = Vec::new();
        for (rowid, payload) in rows {
            let mut cell = Vec::new();
            put_varint(payload.len() as u64, &mut cell);
            put_varint(*rowid, &mut cell);
            cell.extend_from_slice(payload);
            cells.push(cell);
        }
        let ptr_base = base + 8;
        let mut page = vec![0u8; page_size];
        page[base] = 0x0D;
        page[base + 3..base + 5].copy_from_slice(&(cells.len() as u16).to_be_bytes());
        let mut content = page_size;
        for (i, cell) in cells.iter().enumerate() {
            content -= cell.len();
            page[content..content + cell.len()].copy_from_slice(cell);
            page[ptr_base + i * 2..ptr_base + i * 2 + 2]
                .copy_from_slice(&(content as u16).to_be_bytes());
        }
        page[base + 5..base + 7].copy_from_slice(&(content as u16).to_be_bytes());
        page
    }

    fn build_test_db() -> Vec<u8> {
        let page_size = 512usize;
        let master_sql =
            "CREATE TABLE \"pinyin\" (\"jp\" TEXT,\"key\" TEXT,\"value\" TEXT,\"weight\" INTEGER DEFAULT 0)";
        let master_row = record(&[
            SqlValue::Text("table".into()),
            SqlValue::Text("pinyin".into()),
            SqlValue::Text("pinyin".into()),
            SqlValue::Integer(2),
            SqlValue::Text(master_sql.into()),
        ]);
        let page1 = leaf_page(&[(1, master_row)], page_size, 100);
        let rows = vec![
            (
                1,
                record(&[
                    SqlValue::Text("a".into()),
                    SqlValue::Text("a".into()),
                    SqlValue::Text("啊".into()),
                    SqlValue::Integer(26287),
                ]),
            ),
            (
                2,
                record(&[
                    SqlValue::Text("zhong".into()),
                    SqlValue::Text("zhong'guo".into()),
                    SqlValue::Text("中国".into()),
                    SqlValue::Integer(50000),
                ]),
            ),
            (
                3,
                record(&[
                    SqlValue::Text("x".into()),
                    SqlValue::Text("".into()),
                    SqlValue::Text("".into()),
                    SqlValue::Integer(1),
                ]),
            ),
        ];
        let page2 = leaf_page(&rows, page_size, 0);
        let mut db = page1;
        db[..16].copy_from_slice(SQLITE_MAGIC);
        db[16..18].copy_from_slice(&(page_size as u16).to_be_bytes());
        db[18] = 1;
        db[19] = 1;
        db[56..60].copy_from_slice(&1u32.to_be_bytes());
        db.extend_from_slice(&page2);
        db
    }

    #[test]
    fn read_minimal_sqlite_table() {
        let path = tmp_path();
        std::fs::write(&path, build_test_db()).unwrap();
        let db = SqliteDb::open(&path).unwrap();
        let tables = db.tables().unwrap();
        assert_eq!(tables.len(), 1);
        assert_eq!(tables[0].name, "pinyin");
        assert_eq!(tables[0].columns, vec!["jp", "key", "value", "weight"]);
        let mut rows = Vec::new();
        let n = db
            .for_each_entry("pinyin", |k, v, w| rows.push((k.to_string(), v.to_string(), w)))
            .unwrap();
        assert_eq!(n, 2);
        assert_eq!(rows[0], ("a".to_string(), "啊".to_string(), 26287));
        assert_eq!(rows[1], ("zhong'guo".to_string(), "中国".to_string(), 50000));
        // 表名大小写不敏感
        assert!(db.for_each_entry("PINYIN", |_, _, _| {}).is_ok());
        assert!(db.for_each_entry("not_exist", |_, _, _| {}).is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn reject_bad_file() {
        let path = tmp_path();
        std::fs::write(&path, b"not a sqlite database").unwrap();
        assert!(SqliteDb::open(&path).is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn parse_create_table_columns() {
        let cols = parse_columns(
            "CREATE TABLE '郑码' (\n\t\"key\"\tTEXT,\n\t\"value\"\tTEXT,\n\t\"weight\"\tINTEGER,\n\tPRIMARY KEY(\"key\",\"value\")\n)",
        );
        assert_eq!(cols, vec!["key", "value", "weight"]);
    }
}
