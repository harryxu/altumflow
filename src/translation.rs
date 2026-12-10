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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Google,
    Bing,
    Ecdict,
}

impl Provider {
    pub const ALL: [Self; 3] = [Self::Google, Self::Bing, Self::Ecdict];

    pub fn name(self) -> &'static str {
        match self {
            Self::Google => "Google Translate",
            Self::Bing => "Bing Translator",
            Self::Ecdict => "ECDICT",
        }
    }

    /// SVG data for the provider's brand icon, or `None` when the provider has no icon.
    pub fn icon(self) -> Option<&'static [u8]> {
        match self {
            Self::Google => Some(include_bytes!("../assets/providers/google.svg")),
            Self::Bing => Some(include_bytes!("../assets/providers/bing.svg")),
            Self::Ecdict => None,
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Google => 0,
            Self::Bing => 1,
            Self::Ecdict => 2,
        }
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

#[cfg(test)]
mod tests {
    use super::Provider;

    #[test]
    fn provider_icons_are_svg_or_absent() {
        for provider in [Provider::Google, Provider::Bing] {
            let icon = provider.icon().expect("provider has an icon");
            assert!(std::str::from_utf8(icon).unwrap().starts_with("<svg"));
        }
        assert!(Provider::Ecdict.icon().is_none());
    }
}
