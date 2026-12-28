//! 用户层词库：自学习新词与动态调频的权重覆盖。
//!
//! 文本格式：每行 `key\tvalue\tweight`，UTF-8，按 `(key, value)` 升序保存。
//! 写盘走独立线程，临时文件 + rename 原子替换，不阻塞输入线程。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserEntry {
    pub key: String,
    pub value: String,
    pub weight: u32,
}

#[derive(Debug, Default, Clone)]
pub struct UserDb {
    /// 按 `(key, value)` 升序
    entries: Vec<UserEntry>,
    dirty: bool,
}

impl UserDb {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> &[UserEntry] {
        &self.entries
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn clear_dirty(&mut self) {
        self.dirty = false;
    }

    /// 从文本解析（忽略空行、`#` 注释与非法行）。
    pub fn from_text(text: &str) -> Self {
        let mut db = Self::new();
        for raw in text.trim_start_matches('\u{feff}').lines() {
            let line = raw.trim_end_matches(['\r', '\n']);
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut parts = line.splitn(3, '\t');
            let (Some(key), Some(value), Some(weight)) =
                (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let key = key.trim().to_ascii_lowercase();
            let value = value.trim().to_string();
            if key.is_empty()
                || value.is_empty()
                || !key.bytes().all(|b| b.is_ascii_lowercase() || b == b'\'')
            {
                continue;
            }
            let weight = weight.trim().parse::<u32>().unwrap_or(0);
            db.upsert_raw(key, value, weight);
        }
        db.dirty = false;
        db
    }

    /// 加载用户词库文件；不存在时返回空库。
    pub fn load(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::from_text(&text),
            Err(_) => Self::new(),
        }
    }

    fn lower_bound(&self, key: &str, value: &str) -> usize {
        self.entries
            .partition_point(|e| (e.key.as_str(), e.value.as_str()) < (key, value))
    }

    fn upsert_raw(&mut self, key: String, value: String, weight: u32) -> bool {
        let i = self.lower_bound(&key, &value);
        if let Some(e) = self.entries.get_mut(i) {
            if e.key == key && e.value == value {
                let changed = e.weight != weight;
                e.weight = weight;
                return changed;
            }
        }
        self.entries.insert(i, UserEntry { key, value, weight });
        true
    }

    /// 查询用户层中某条目的权重。
    pub fn get(&self, key: &str, value: &str) -> Option<u32> {
        let i = self.lower_bound(key, value);
        self.entries
            .get(i)
            .filter(|e| e.key == key && e.value == value)
            .map(|e| e.weight)
    }

    /// 设置权重（覆盖或新增）；返回是否有变化。
    pub fn set(&mut self, key: &str, value: &str, weight: u32) -> bool {
        let changed = self.upsert_raw(key.to_string(), value.to_string(), weight);
        if changed {
            self.dirty = true;
        }
        changed
    }

    /// 用给定条目整体替换用户层（按 `(key, value)` 排序去重，重复保留较高权重），并标记脏。
    pub fn replace_all(&mut self, mut entries: Vec<UserEntry>) {
        entries.sort_by(|a, b| {
            a.key
                .cmp(&b.key)
                .then_with(|| a.value.cmp(&b.value))
        });
        let mut out: Vec<UserEntry> = Vec::with_capacity(entries.len());
        for e in entries {
            if let Some(last) = out.last_mut() {
                if last.key == e.key && last.value == e.value {
                    if e.weight > last.weight {
                        last.weight = e.weight;
                    }
                    continue;
                }
            }
            out.push(e);
        }
        self.entries = out;
        self.dirty = true;
    }

    /// 删除条目（撤销自学习）；返回是否存在并被删除。
    pub fn remove(&mut self, key: &str, value: &str) -> bool {
        let i = self.lower_bound(key, value);
        if self
            .entries
            .get(i)
            .map(|e| e.key == key && e.value == value)
            .unwrap_or(false)
        {
            self.entries.remove(i);
            self.dirty = true;
            true
        } else {
            false
        }
    }

    /// 精确 key 的条目。
    pub fn for_key(&self, key: &str) -> &[UserEntry] {
        let lo = self.entries.partition_point(|e| e.key.as_str() < key);
        let mut hi = lo;
        while hi < self.entries.len() && self.entries[hi].key == key {
            hi += 1;
        }
        &self.entries[lo..hi]
    }

    /// key 前缀匹配的条目。
    pub fn for_prefix<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = &'a UserEntry> + 'a {
        let lo = self.entries.partition_point(|e| e.key.as_str() < prefix);
        self.entries[lo..]
            .iter()
            .take_while(move |e| e.key.starts_with(prefix))
    }

    /// 简拼 jp 匹配的条目。
    pub fn for_jp<'a>(&'a self, jp: &'a str) -> impl Iterator<Item = &'a UserEntry> + 'a {
        self.entries
            .iter()
            .filter(move |e| yzime_dict::jp_of_key(&e.key) == jp)
    }

    pub fn serialize(&self) -> String {
        let mut out = String::with_capacity(self.entries.len() * 24);
        for e in &self.entries {
            out.push_str(&e.key);
            out.push('\t');
            out.push_str(&e.value);
            out.push('\t');
            out.push_str(&e.weight.to_string());
            out.push('\n');
        }
        out
    }

    /// 同步原子写盘（临时文件 + rename）。
    pub fn save_sync(&self, path: &Path) -> std::io::Result<()> {
        write_atomic(path, &self.serialize())
    }
}

/// 临时文件 + rename 原子写入。
pub fn write_atomic(path: &Path, data: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data.as_bytes())?;
        f.flush()?;
        let _ = f.sync_all();
    }
    std::fs::rename(&tmp, path)
}

struct SaveJob {
    path: PathBuf,
    data: String,
    done: Option<Sender<()>>,
}

/// 后台保存线程：合并积压任务，只落盘最新快照。
pub struct AsyncSaver {
    tx: Option<Sender<SaveJob>>,
    handle: Option<JoinHandle<()>>,
}

impl AsyncSaver {
    pub fn start() -> Self {
        let (tx, rx) = mpsc::channel::<SaveJob>();
        let handle = std::thread::Builder::new()
            .name("yzime-user-save".to_string())
            .spawn(move || {
                while let Ok(mut job) = rx.recv() {
                    let mut pending = Vec::new();
                    while let Ok(next) = rx.try_recv() {
                        if let Some(done) = job.done.take() {
                            pending.push(done);
                        }
                        job = next;
                    }
                    let _ = write_atomic(&job.path, &job.data);
                    for done in pending {
                        let _ = done.send(());
                    }
                    if let Some(done) = job.done.take() {
                        let _ = done.send(());
                    }
                }
            })
            .ok();
        Self {
            tx: Some(tx),
            handle,
        }
    }

    /// 提交一次保存请求（非阻塞）。
    pub fn save(&self, path: PathBuf, data: String) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(SaveJob {
                path,
                data,
                done: None,
            });
        }
    }

    /// 提交保存并等待后台线程写盘完成（用于词库管理等需要确认落盘的场景）。
    pub fn save_and_wait(&self, path: PathBuf, data: String) {
        let (done_tx, done_rx) = mpsc::channel();
        if let Some(tx) = &self.tx {
            if tx
                .send(SaveJob {
                    path,
                    data,
                    done: Some(done_tx),
                })
                .is_ok()
            {
                let _ = done_rx.recv();
            }
        }
    }
}

impl Drop for AsyncSaver {
    fn drop(&mut self) {
        // 关闭通道，后台线程写完剩余任务后退出
        self.tx.take();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_query() {
        let mut db = UserDb::new();
        assert!(db.set("zhong'guo", "中国", 5001));
        assert!(db.set("zhong'guo'ren'min", "中国人民", 5000));
        assert!(db.set("shi", "是", 1200));
        assert!(!db.set("shi", "是", 1200));
        assert!(db.is_dirty());
        assert_eq!(db.len(), 3);
        assert_eq!(db.get("shi", "是"), Some(1200));
        assert_eq!(db.get("shi", "时"), None);

        // 排序：按 (key, value) 升序
        let text = db.serialize();
        assert_eq!(
            text,
            "shi\t是\t1200\nzhong'guo\t中国\t5001\nzhong'guo'ren'min\t中国人民\t5000\n"
        );

        let db2 = UserDb::from_text(&text);
        assert!(!db2.is_dirty());
        assert_eq!(db2.len(), 3);
        assert_eq!(db2.for_key("zhong'guo").len(), 1);
        assert_eq!(db2.for_prefix("zhong'guo").count(), 2);
        assert_eq!(db2.for_jp("z'g'r'm").count(), 1);
        assert_eq!(db2.for_jp("z'g").count(), 1);

        // 权重覆盖与删除
        let mut db3 = db2.clone();
        assert!(db3.set("shi", "是", 999));
        assert_eq!(db3.get("shi", "是"), Some(999));
        assert!(db3.remove("shi", "是"));
        assert!(!db3.remove("shi", "是"));
        assert_eq!(db3.len(), 2);
    }

    #[test]
    fn parse_ignores_bad_lines() {
        let text = "\u{feff}# comment\n\nbad line\nABC\t测试\t10\nhao\t好\tnotnum\n";
        let db = UserDb::from_text(text);
        assert_eq!(db.len(), 2);
        assert_eq!(db.get("abc", "测试"), Some(10));
        assert_eq!(db.get("hao", "好"), Some(0));
    }

    #[test]
    fn atomic_write() {
        let mut path = std::env::temp_dir();
        path.push(format!("yzime_userdb_test_{}.yzu", std::process::id()));
        let mut db = UserDb::new();
        db.set("nihao", "你好", 6000);
        db.save_sync(&path).unwrap();
        let loaded = UserDb::load(&path);
        assert_eq!(loaded.get("nihao", "你好"), Some(6000));
        let _ = std::fs::remove_file(&path);
    }
}
