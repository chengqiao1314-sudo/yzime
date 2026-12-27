//! 拼音/双拼解析与候选引擎。

pub mod engine;
pub mod pinyin;

pub use engine::{Candidate, CandidateSource, Engine, QueryResult};
pub use pinyin::{parse_full, parse_shuangpin, Fuzzy, Parsed, Scheme};
