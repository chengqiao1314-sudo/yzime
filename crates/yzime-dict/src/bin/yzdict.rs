//! `yzdict`：构建/检查 `pinyin.yzd`。

use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use yzime_dict::{build_from_tsv, Dict};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        print_help();
        return ExitCode::from(2);
    }
    match args[1].as_str() {
        "build" => {
            if args.len() < 4 {
                print_help();
                return ExitCode::from(2);
            }
            let src = PathBuf::from(&args[2]);
            let dst = PathBuf::from(&args[3]);
            let t0 = Instant::now();
            let file = match File::open(&src) {
                Ok(f) => f,
                Err(e) => {
                    eprintln!("打开源词库失败: {e}");
                    return ExitCode::from(1);
                }
            };
            match build_from_tsv(BufReader::with_capacity(1 << 20, file), &dst) {
                Ok(stats) => {
                    println!(
                        "完成: 有效行 {} -> 去重条目 {}，jp 组 {}，输出 {:.1} MB，耗时 {:.2}s",
                        stats.raw_lines,
                        stats.entries,
                        stats.jp_count,
                        stats.bytes as f64 / 1048576.0,
                        t0.elapsed().as_secs_f64()
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("构建失败: {e}");
                    ExitCode::from(1)
                }
            }
        }
        "dump" => {
            if args.len() < 4 {
                print_help();
                return ExitCode::from(2);
            }
            let src = PathBuf::from(&args[2]);
            let dst = PathBuf::from(&args[3]);
            let d = match Dict::open(&src) {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("打开词典失败: {e}");
                    return ExitCode::from(1);
                }
            };
            let file = match File::create(&dst) {
                Ok(f) => f,
                Err(e) => {
                    eprintln!("创建输出文件失败: {e}");
                    return ExitCode::from(1);
                }
            };
            let mut w = BufWriter::with_capacity(1 << 20, file);
            let mut n = 0usize;
            for i in 0..d.len() {
                let line = format!(
                    "{}\t{}\t{}\n",
                    d.entry_key(i),
                    d.entry_value(i),
                    d.entry_weight(i)
                );
                if let Err(e) = w.write_all(line.as_bytes()) {
                    eprintln!("写入失败: {e}");
                    return ExitCode::from(1);
                }
                n += 1;
            }
            if let Err(e) = w.flush() {
                eprintln!("写入失败: {e}");
                return ExitCode::from(1);
            }
            println!("已导出 {n} 条 -> {}", dst.display());
            ExitCode::SUCCESS
        }
        "info" => {
            if args.len() < 3 {
                print_help();
                return ExitCode::from(2);
            }
            let t0 = Instant::now();
            match Dict::open(&PathBuf::from(&args[2])) {
                Ok(d) => {
                    println!(
                        "词典条目 {}，jp 组 {}，打开耗时 {:.2}ms",
                        d.len(),
                        d.jp_count(),
                        t0.elapsed().as_secs_f64() * 1000.0
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("打开失败: {e}");
                    ExitCode::from(1)
                }
            }
        }
        _ => {
            print_help();
            ExitCode::from(2)
        }
    }
}

fn print_help() {
    println!(
        "用法:\n  yzdict build <词库txt/tsv> <输出.yzd>\n  yzdict dump <词典.yzd> <输出.tsv>\n  yzdict info <词典.yzd>"
    );
    let _ = BufWriter::new(std::io::stdout());
}
