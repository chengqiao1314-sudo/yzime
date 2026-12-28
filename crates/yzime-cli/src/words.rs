//! `yzime-cli words`：用户词库导入/整理/导出/查看/删除。

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use yzime_core::vocab::{
    merge_entries, organize_user, parse_text_entries, save_user_with_backup, ImportOptions,
    OrganizeOptions,
};
use yzime_core::{Scheme, UserDb, UserEntry};
use yzime_dict::sqlite::SqliteDb;

pub fn run(args: &[String]) -> ExitCode {
    let mut user_path: Option<PathBuf> = None;
    let mut default_weight: u32 = 5000;
    let mut min_weight: u32 = 0;
    let mut dry_run = false;
    let mut limit: usize = 50;
    let mut key_prefix: Option<String> = None;
    let mut scheme = Scheme::Pinyin;
    let mut pos: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--user" => {
                i += 1;
                user_path = args.get(i).map(PathBuf::from);
            }
            "--default-weight" => {
                i += 1;
                default_weight = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(5000);
            }
            "--min-weight" => {
                i += 1;
                min_weight = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(0);
            }
            "--dry-run" => dry_run = true,
            "--limit" => {
                i += 1;
                limit = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(50);
            }
            "--key" => {
                i += 1;
                key_prefix = args.get(i).cloned();
            }
            "--scheme" => {
                i += 1;
                scheme = match args.get(i).map(|s| s.as_str()) {
                    Some("xhsp") | Some("xiaohe") => Scheme::Xiaohe,
                    Some("wubi") | Some("wubi98") | Some("wubi86") => Scheme::Wubi,
                    _ => Scheme::Pinyin,
                };
            }
            "-h" | "--help" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            other => pos.push(other.to_string()),
        }
        i += 1;
    }

    let Some(user_path) = user_path else {
        eprintln!("缺少 --user <user.yzu>");
        print_help();
        return ExitCode::from(2);
    };
    let Some(cmd) = pos.first() else {
        print_help();
        return ExitCode::from(2);
    };
    match cmd.as_str() {
        "import" => {
            let Some(file) = pos.get(1) else {
                eprintln!("用法: yzime-cli words --user <user.yzu> import <file.txt|.tsv>");
                return ExitCode::from(2);
            };
            import_text(
                &user_path,
                Path::new(file),
                default_weight,
                min_weight,
                scheme,
                dry_run,
            )
        }
        "import-db" => {
            let Some(db) = pos.get(1) else {
                eprintln!("用法: yzime-cli words --user <user.yzu> import-db <ciku.db> [表名]");
                return ExitCode::from(2);
            };
            import_db(
                &user_path,
                Path::new(db),
                pos.get(2).map(|s| s.as_str()),
                min_weight,
                scheme,
                dry_run,
            )
        }
        "organize" => organize(&user_path, min_weight, scheme, dry_run),
        "list" => list(&user_path, key_prefix.as_deref(), limit),
        "remove" => {
            let (Some(key), Some(value)) = (pos.get(1), pos.get(2)) else {
                eprintln!("用法: yzime-cli words --user <user.yzu> remove <key> <value>");
                return ExitCode::from(2);
            };
            remove(&user_path, key, value)
        }
        "export" => {
            let Some(out) = pos.get(1) else {
                eprintln!("用法: yzime-cli words --user <user.yzu> export <out.txt>");
                return ExitCode::from(2);
            };
            export(&user_path, Path::new(out))
        }
        "stats" => stats(&user_path),
        other => {
            eprintln!("未知子命令: {other}");
            print_help();
            ExitCode::from(2)
        }
    }
}

fn import_text(
    user_path: &Path,
    file: &Path,
    default_weight: u32,
    min_weight: u32,
    scheme: Scheme,
    dry_run: bool,
) -> ExitCode {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!(
                "读取 {} 失败：{e}（仅支持 UTF-8 文本）",
                file.display()
            );
            return ExitCode::from(1);
        }
    };
    let parsed = parse_text_entries(&text, default_weight);
    let mut user = UserDb::load(user_path);
    let stats = merge_entries(
        &mut user,
        parsed.entries,
        ImportOptions {
            default_weight,
            min_weight,
            scheme,
        },
        |_, _| None,
    );
    println!(
        "解析: 有效 {} 行（无效 {} 行）；合并: 新增 {}，更新 {}，未变 {}，低于阈值跳过 {}",
        parsed.valid_lines,
        parsed.invalid_lines,
        stats.added,
        stats.updated,
        stats.unchanged,
        stats.skipped_low
    );
    finish(user_path, &user, stats.added + stats.updated > 0, dry_run)
}

fn import_db(
    user_path: &Path,
    db_path: &Path,
    table: Option<&str>,
    min_weight: u32,
    scheme: Scheme,
    dry_run: bool,
) -> ExitCode {
    let db = match SqliteDb::open(db_path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("打开数据库 {} 失败：{e}", db_path.display());
            return ExitCode::from(1);
        }
    };
    let table_name = match table {
        Some(t) => t.to_string(),
        None => match db.pick_table("pinyin") {
            Ok(t) => t,
            Err(e) => {
                eprintln!("选择词库表失败：{e}");
                return ExitCode::from(1);
            }
        },
    };
    let mut entries: Vec<UserEntry> = Vec::new();
    let read = match db.for_each_entry(&table_name, |k, v, w| {
        entries.push(UserEntry {
            key: k.to_string(),
            value: v.to_string(),
            weight: w,
        });
    }) {
        Ok(n) => n,
        Err(e) => {
            eprintln!("读取表 {table_name} 失败：{e}");
            return ExitCode::from(1);
        }
    };
    let mut user = UserDb::load(user_path);
    let stats = merge_entries(
        &mut user,
        entries,
        ImportOptions {
            default_weight: 0,
            min_weight,
            scheme,
        },
        |_, _| None,
    );
    println!(
        "表 {table_name}: 读取 {read} 行；合并: 有效 {}，无效 {}，新增 {}，更新 {}，未变 {}，低于阈值跳过 {}",
        stats.valid, stats.invalid, stats.added, stats.updated, stats.unchanged, stats.skipped_low
    );
    finish(user_path, &user, stats.added + stats.updated > 0, dry_run)
}

fn organize(user_path: &Path, min_weight: u32, scheme: Scheme, dry_run: bool) -> ExitCode {
    let mut user = UserDb::load(user_path);
    let stats = organize_user(&mut user, OrganizeOptions { min_weight, scheme });
    println!(
        "整理: {} 条 -> {} 条；清理无效 {}，清理低权重 {}，合并重复 {}",
        stats.before, stats.after, stats.removed_invalid, stats.removed_low, stats.merged
    );
    let changed = stats.removed_invalid > 0 || stats.removed_low > 0 || stats.merged > 0;
    finish(user_path, &user, changed, dry_run)
}

fn list(user_path: &Path, prefix: Option<&str>, limit: usize) -> ExitCode {
    let user = UserDb::load(user_path);
    let mut shown = 0usize;
    for e in user.entries() {
        if let Some(p) = prefix {
            if !e.key.starts_with(p) {
                continue;
            }
        }
        if limit > 0 && shown >= limit {
            break;
        }
        println!("{}\t{}\t{}", e.key, e.value, e.weight);
        shown += 1;
    }
    println!("用户层共 {} 条，显示 {} 条", user.len(), shown);
    ExitCode::SUCCESS
}

fn remove(user_path: &Path, key: &str, value: &str) -> ExitCode {
    let mut user = UserDb::load(user_path);
    if !user.remove(key, value) {
        eprintln!("未找到条目：{key}\t{value}");
        return ExitCode::from(1);
    }
    match save_user_with_backup(&user, user_path) {
        Ok(bak) => {
            println!("已删除：{key}\t{value}；当前用户层 {} 条", user.len());
            if let Some(b) = bak {
                println!("已备份原文件 -> {}", b.display());
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("保存失败：{e}");
            ExitCode::from(1)
        }
    }
}

fn export(user_path: &Path, out: &Path) -> ExitCode {
    let user = UserDb::load(user_path);
    match std::fs::write(out, user.serialize()) {
        Ok(()) => {
            println!("已导出 {} 条 -> {}", user.len(), out.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("导出失败：{e}");
            ExitCode::from(1)
        }
    }
}

fn stats(user_path: &Path) -> ExitCode {
    let user = UserDb::load(user_path);
    println!("用户词库 {}：{} 条", user_path.display(), user.len());
    ExitCode::SUCCESS
}

fn finish(user_path: &Path, user: &UserDb, changed: bool, dry_run: bool) -> ExitCode {
    if dry_run {
        println!("[dry-run] 未写盘；模拟后用户层共 {} 条", user.len());
        return ExitCode::SUCCESS;
    }
    if !changed {
        println!("无变化，未写盘；用户层共 {} 条", user.len());
        return ExitCode::SUCCESS;
    }
    match save_user_with_backup(user, user_path) {
        Ok(bak) => {
            println!("已保存用户层共 {} 条 -> {}", user.len(), user_path.display());
            if let Some(b) = bak {
                println!("已备份原文件 -> {}", b.display());
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("保存失败：{e}");
            ExitCode::from(1)
        }
    }
}

fn print_help() {
    println!(
        "用法: yzime-cli words --user <user.yzu> <子命令> [选项]\n\
子命令:\n\
  import <file.txt|.tsv>        导入文本/TSV（key\\tvalue[\\tweight] 或 key=value[=weight]）\n\
  import-db <ciku.db> [表名]    从影子 SQLite 词库表导入（表名省略时自动选择）\n\
  organize                      整理用户层（去重、清理无效/低权重条目）\n\
  list [--key 前缀] [--limit N] 查看用户层条目（默认显示 50 条，--limit 0 显示全部）\n\
  remove <key> <value>          删除指定条目\n\
  export <out.txt>              导出为 TSV 文本\n\
  stats                         查看用户层条目数\n\
选项:\n\
  --scheme pinyin|xhsp|wubi  当前方案（默认 pinyin；用于把编码规范化为词库 key）\n\
  --default-weight N   文本行缺少权重时的默认权重（默认 5000）\n\
  --min-weight N       低于该权重的条目跳过/清理（默认 0 表示不过滤）\n\
  --dry-run            只统计不写盘\n\
写入前自动备份原 user.yzu 为 user.yzu.bak，并以临时文件 + rename 原子替换。"
    );
}
