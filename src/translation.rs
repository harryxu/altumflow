use std::time::Duration;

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
    Microsoft,
}

impl Provider {
    pub const ALL: [Self; 2] = [Self::Google, Self::Microsoft];

    pub fn name(self) -> &'static str {
        match self {
            Self::Google => "Google Translate",
            Self::Microsoft => "Microsoft Translator",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Google => 0,
            Self::Microsoft => 1,
        }
    }
}

pub struct Translation {
    pub text: String,
}

pub trait TranslationBackend {
    async fn translate(
        &self,
        source: &str,
        source_language: Option<Language>,
        target: Language,
    ) -> Translation;
}

pub struct PreviewBackend(pub Provider);

impl TranslationBackend for PreviewBackend {
    async fn translate(
        &self,
        source: &str,
        source_language: Option<Language>,
        target: Language,
    ) -> Translation {
        let sample = match (
            self.0,
            source.to_ascii_lowercase().as_str(),
            source_language,
            target,
        ) {
            (_, "approval", None | Some(Language::English), Language::English) => Some("approval"),
            (Provider::Google, "approval", None | Some(Language::English), Language::Chinese) => {
                Some("批准")
            }
            (
                Provider::Microsoft,
                "approval",
                None | Some(Language::English),
                Language::Chinese,
            ) => Some("许可"),
            (_, "approval", None | Some(Language::English), Language::Japanese) => Some("承認"),
            (_, "approval", None | Some(Language::English), Language::Korean) => Some("승인"),
            (_, "approval", None | Some(Language::English), Language::French) => {
                Some("approbation")
            }
            (_, "approval", None | Some(Language::English), Language::German) => {
                Some("Genehmigung")
            }
            _ => None,
        };
        let (text, delay) = if let Some(sample) = sample {
            (sample.to_owned(), 150)
        } else if source_language == Some(target) {
            (source.to_owned(), 200)
        } else {
            (
                format!("Simulated {} translation\n{source}", target.name()),
                400,
            )
        };
        futures_timer::Delay::new(Duration::from_millis(delay)).await;
        Translation { text }
    }
}
