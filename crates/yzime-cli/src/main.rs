//! `yzime-cli`：命令行查询、词库管理与基准工具。

mod words;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use yzime_core::{Engine, Fuzzy, Fzm, PhraseTable, S2t, Scheme, UserDb};
use yzime_dict::Dict;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|s| s.as_str()) == Some("words") {
        return words::run(&args[2..]);
    }
    let mut dict_path: Option<PathBuf> = None;
    let mut user_path: Option<PathBuf> = None;
    let mut data_dir: Option<PathBuf> = None;
    let mut traditional = false;
    let mut queries: Vec<String> = Vec::new();
    let mut scheme = Scheme::Pinyin;
    let mut fuzzy = false;
    let mut limit: usize = 10;
    let mut bench: usize = 0;
    let mut english = false;
    let mut z_guide = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--dict" => {
                i += 1;
                dict_path = args.get(i).map(PathBuf::from);
            }
            "--user" => {
                i += 1;
                user_path = args.get(i).map(PathBuf::from);
            }
            "--data" => {
                i += 1;
                data_dir = args.get(i).map(PathBuf::from);
            }
            "--traditional" => traditional = true,
            "--query" | "-q" => {
                i += 1;
                if let Some(q) = args.get(i) {
                    queries.push(q.clone());
                }
            }
            "--scheme" => {
                i += 1;
                scheme = yzime_core::scheme_from_arg(
                    args.get(i).map(|s| s.as_str()).unwrap_or(""),
                );
            }
            "--fuzzy" => fuzzy = true,
            "--english" => english = true,
            "--z-guide" => z_guide = true,
            "--limit" => {
                i += 1;
                limit = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(10);
            }
            "--bench" => {
                i += 1;
                bench = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(1000);
            }
            "--help" | "-h" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            other => {
                queries.push(other.to_string());
            }
        }
        i += 1;
    }

    let dict_path = match dict_path {
        Some(p) => p,
        None => {
            eprintln!("缺少 --dict");
            print_help();
            return ExitCode::from(2);
        }
    };

    let t0 = Instant::now();
    let dict = match Dict::open(&dict_path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("打开词典失败: {e}");
            return ExitCode::from(1);
        }
    };
    let open_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let user = user_path
        .as_ref()
        .map(|p| UserDb::load(p))
        .unwrap_or_default();
    let mut engine = Engine::with_user(
        dict,
        user,
        scheme,
        if fuzzy { Fuzzy::common() } else { Fuzzy::none() },
    );
    if english || z_guide {
        let dir = dict_path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        if english {
            if let Ok(d) = Dict::open(&dir.join("English.yzd")) {
                engine.set_english_dict(Some(d));
            }
        }
        if z_guide {
            if let Ok(d) = Dict::open(&dir.join("pinyin.yzd")) {
                engine.set_pinyin_dict(Some(d));
                engine.set_z_guide(true);
            }
        }
    }
    let s2t = if let Some(dir) = &data_dir {
        let customs = PhraseTable::load(&dir.join("customs.txt"));
        let symbols = PhraseTable::load_symbols(&dir.join("symbol.txt"));
        let fzm = Fzm::load(&dir.join("@fzm.txt"));
        engine.set_phrase_tables(customs, symbols, fzm);
        S2t::load(&dir.join("@s2t.txt"))
    } else {
        S2t::default()
    };

    if queries.is_empty() {
        println!(
            "词典条目 {}，jp 组 {}，用户层 {} 条，打开 {:.2}ms",
            engine.dict().len(),
            engine.dict().jp_count(),
            engine.user().len(),
            open_ms
        );
        return ExitCode::SUCCESS;
    }

    for q in &queries {
        let t = Instant::now();
        if english {
            let cands = engine.query_english(q, limit);
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            println!("英文输入: {}  耗时: {:.3}ms  候选: {}", q, ms, cands.len());
            for (n, c) in cands.iter().enumerate() {
                println!("  {:>2}. {}  [{} w={} {:?}]", n + 1, c.value, c.key, c.weight, c.source);
            }
            continue;
        }
        let res = engine.query(q, limit);
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        println!(
            "输入: {}  解析: {}  耗时: {:.3}ms  候选: {}",
            q,
            res.parsed
                .as_ref()
                .map(|p| format!("{} ({})", p.key_prefix(), if p.complete { "完整" } else { "前缀" }))
                .unwrap_or_else(|| "无".to_string()),
            ms,
            res.candidates.len()
        );
        for (n, c) in res.candidates.iter().enumerate() {
            let shown = if traditional && !s2t.is_empty() {
                s2t.convert(&c.value)
            } else {
                c.value.clone()
            };
            println!(
                "  {:>2}. {}  [{} w={} {:?}{}]",
                n + 1,
                shown,
                c.key,
                c.weight,
                c.source,
                if c.rest_letters > 0 {
                    format!(" rest={}", c.rest_letters)
                } else {
                    String::new()
                }
            );
        }
    }

    if bench > 0 {
        let inputs = ["zhong", "zhongguo", "zho", "zhongg", "zg", "zgr", "ren", "shi", "wo", "nihao", "xian", "zhongguorenmin"];
        let t = Instant::now();
        let mut total = 0usize;
        for k in 0..bench {
            let q = inputs[k % inputs.len()];
            total += engine.query(q, 100).candidates.len();
        }
        let dt = t.elapsed().as_secs_f64() * 1000.0;
        println!(
            "基准: {} 次查询共 {:.2}ms，平均 {:.3}ms/次，候选合计 {}",
            bench,
            dt,
            dt / bench as f64,
            total
        );
    }

    ExitCode::SUCCESS
}

fn print_help() {
    println!(
        "用法: yzime-cli --dict <pinyin.yzd|wubi98.yzd> [--user <user.yzu>] [--data <Data目录>] [--traditional] [--scheme pinyin|xhsp|wubi] [--fuzzy] [--limit N] --query <输入>... [--bench N]\n\
       yzime-cli words --user <user.yzu> <import|import-db|organize|list|remove|export|stats> ...（词库管理，详见 words --help）"
    );
}
