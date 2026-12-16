use crate::Language;

pub fn built_in(language: Language) -> [&'static str; 2] {
    match language {
        Language::English => ["en-US-JennyNeural", "en-US-GuyNeural"],
        Language::Chinese => ["zh-CN-XiaoxiaoNeural", "zh-CN-YunxiNeural"],
        Language::Japanese => ["ja-JP-NanamiNeural", "ja-JP-KeitaNeural"],
        Language::Korean => ["ko-KR-SunHiNeural", "ko-KR-InJoonNeural"],
        Language::French => ["fr-FR-YvetteNeural", "fr-FR-YvesNeural"],
        Language::German => ["de-DE-TanjaNeural", "de-DE-ChristophNeural"],
    }
}

// Only accept short names, including regional variants such as zh-CN-liaoning.
pub fn matches(language: Language, id: &str) -> bool {
    let (Some((code, _)), Some((locale, name))) = (id.split_once('-'), id.rsplit_once('-')) else {
        return false;
    };
    id.len() <= 128
        && code == &built_in(language)[0][..2]
        && locale.len() >= 5
        && name.ends_with("Neural")
        && name.len() > "Neural".len()
        && id
            .split('-')
            .all(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_names_match_only_their_language_and_cannot_insert_markup() {
        for lang in Language::ALL {
            for voice in built_in(lang) {
                assert!(matches(lang, voice));
            }
        }
        assert!(matches(Language::Chinese, "zh-CN-liaoning-XiaobeiNeural"));
        assert!(!matches(Language::English, "zh-CN-XiaoxiaoNeural"));
        assert!(!matches(Language::English, "en-US-'><voice>Neural"));
    }
}
