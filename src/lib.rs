mod language;
pub mod speech;

pub use language::Language;

#[cfg(doctest)]
#[doc = include_str!("../docs/speech.md")]
mod speech_guide {}
