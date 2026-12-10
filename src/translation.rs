//! Generic translation interfaces shared across providers.
//!
//! Keep this module provider-agnostic and independent of desktop UI (ADR 0004).
//! Implement each concrete provider's [`TranslationProvider`] metadata and
//! [`TranslationBackend`] in its own submodule under `src/translation/`, and
//! register it in `src/settings.rs`.

pub(crate) mod bing;
pub(crate) mod ecdict;
pub(crate) mod google;
mod http;

#[derive(Clone, Copy, PartialEq, Eq)]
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
