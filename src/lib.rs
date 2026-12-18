mod config;
pub mod download;
mod language;
pub mod speech;

pub use config::ConfigFile;
pub use language::Language;

#[cfg(doctest)]
#[doc = include_str!("../docs/speech.md")]
mod speech_guide {}
