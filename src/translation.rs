//! Generic translation interfaces shared across providers.
//!
//! Keep this module provider-agnostic and independent of desktop UI (ADR 0004).
//! Implement each concrete provider's [`TranslationProvider`] metadata and
//! [`TranslationBackend`] in its own submodule under `src/translation/`, and
//! register it in `src/settings.rs`.

pub(crate) mod bing;
pub(crate) mod ecdict;
pub(crate) mod freedict;
pub(crate) mod google;
mod http;
#[cfg(target_os = "macos")]
pub(crate) mod macos_dictionary;
#[cfg(target_os = "macos")]
pub(crate) mod macos_translation;
pub mod workflow;

pub const MAX_SOURCE_BYTES: usize = 128 * 1024;

/// Returns the UTF-8-safe prefix of `pasted` that fits within `max_bytes`
/// when replacing `selected_len` bytes in text of `current_len` bytes.
pub fn clamp_paste_str(
    pasted: &str,
    current_len: usize,
    selected_len: usize,
    max_bytes: usize,
) -> &str {
    let available = max_bytes.saturating_sub(current_len.saturating_sub(selected_len));
    let end = pasted.floor_char_boundary(pasted.len().min(available));
    &pasted[..end]
}

/// Returns the byte range to remove near `cursor` when `text` exceeds `max_bytes`,
/// without splitting a UTF-8 code point.
pub fn overflow_removal_range(
    text: &str,
    cursor: usize,
    max_bytes: usize,
) -> Option<std::ops::Range<usize>> {
    let overflow = text.len().checked_sub(max_bytes)?;
    if overflow == 0 {
        return None;
    }
    let end = if cursor >= overflow && cursor <= text.len() {
        cursor
    } else {
        text.len()
    };
    let start = text.floor_char_boundary(end - overflow);
    Some(start..end)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Language {
    English,
    Chinese,
    Japanese,
    Korean,
    French,
    German,
}

impl Language {
    pub const ALL: [Self; 6] = [
        Self::English,
        Self::Chinese,
        Self::Japanese,
        Self::Korean,
        Self::French,
        Self::German,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Chinese => "Chinese",
            Self::Japanese => "Japanese",
            Self::Korean => "Korean",
            Self::French => "French",
            Self::German => "German",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProviderId(pub &'static str);

impl ProviderId {
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

/// Metadata and identity for a translation provider.
///
/// Implemented by each concrete provider in `src/translation/<provider>.rs`.
/// `id()` is used as the `translators.<id>` config key and UI element suffix;
/// override `icon()` to return colored SVG bytes when the provider has a brand icon.
pub trait TranslationProvider: Send + Sync {
    fn id(&self) -> ProviderId;

    fn name(&self) -> &'static str;

    /// SVG data for the provider's brand icon, or `None` when the provider has no icon.
    fn icon(&self) -> Option<&'static [u8]> {
        None
    }

    fn default_enabled(&self) -> bool {
        false
    }
}

pub struct Translation {
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TranslationError {
    Configuration(&'static str),
    Runtime(&'static str),
}

impl TranslationError {
    pub fn message(self) -> &'static str {
        match self {
            Self::Configuration(message) | Self::Runtime(message) => message,
        }
    }

    pub fn is_configuration(self) -> bool {
        matches!(self, Self::Configuration(_))
    }
}

pub(crate) struct UnconfiguredBackend(pub(crate) &'static str);

impl TranslationBackend for UnconfiguredBackend {
    fn translate(
        &self,
        _: &str,
        _: Option<Language>,
        _: Language,
    ) -> Result<Translation, TranslationError> {
        Err(TranslationError::Configuration(self.0))
    }
}

/// A configured backend. Call this from a background worker because it can block on I/O.
pub trait TranslationBackend: Send + Sync {
    fn translate(
        &self,
        source: &str,
        source_language: Option<Language>,
        target: Language,
    ) -> Result<Translation, TranslationError>;
}
