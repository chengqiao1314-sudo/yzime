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
pub use phrase::{
    comment_display, comment_is_key_sim, comment_position, PhraseEntry, PhraseTable,
};
pub use pinyin::{
    parse_full, parse_shuangpin, parse_shuangpin_layout, scheme_from_arg, Fuzzy, Parsed, Scheme,
    ShuangpinLayout,
};
pub use s2t::S2t;
pub use userdb::{write_atomic, AsyncSaver, UserDb, UserEntry};
