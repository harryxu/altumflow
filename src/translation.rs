pub(crate) mod bing;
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Google,
    Bing,
}

impl Provider {
    pub const ALL: [Self; 2] = [Self::Google, Self::Bing];

    pub fn name(self) -> &'static str {
        match self {
            Self::Google => "Google Translate",
            Self::Bing => "Bing Translator",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Google => 0,
            Self::Bing => 1,
        }
    }
}

pub struct Translation {
    pub text: String,
}

/// A configured backend. Call this from a background worker because it can block on I/O.
pub trait TranslationBackend: Send + Sync {
    fn translate(
        &self,
        source: &str,
        source_language: Option<Language>,
        target: Language,
    ) -> Result<Translation, &'static str>;
}
