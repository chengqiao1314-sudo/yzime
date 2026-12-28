//! 拼音/双拼解析与候选引擎。

pub mod engine;
pub mod pinyin;
pub mod userdb;

pub use engine::{
    Candidate, CandidateSource, Engine, ExactEntry, FreqOptions, QueryResult,
};
pub use pinyin::{parse_full, parse_shuangpin, Fuzzy, Parsed, Scheme};
pub use userdb::{write_atomic, AsyncSaver, UserDb, UserEntry};
