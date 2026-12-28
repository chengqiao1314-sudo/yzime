//! 拼音/双拼解析与候选引擎。

pub mod engine;
pub mod fzm;
pub mod phrase;
pub mod pinyin;
pub mod s2t;
pub mod userdb;
pub mod vocab;

pub use engine::{Candidate, CandidateSource, Engine, ExactEntry, FreqOptions, QueryResult};
pub use fzm::Fzm;
pub use phrase::{PhraseEntry, PhraseTable};
pub use pinyin::{parse_full, parse_shuangpin, Fuzzy, Parsed, Scheme};
pub use s2t::S2t;
pub use userdb::{write_atomic, AsyncSaver, UserDb, UserEntry};
