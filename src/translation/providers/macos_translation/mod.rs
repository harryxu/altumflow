mod settings;

pub(super) use settings::provider_settings;

use std::{ptr, slice};

use crate::translation::{
    Language, ProviderId, Translation, TranslationBackend, TranslationError, TranslationProvider,
};

const MACOS_TRANSLATION_PROVIDER: MacosTranslationProvider = MacosTranslationProvider;

const UNAVAILABLE_OS_ERROR: &str =
    "macOS Translation requires macOS 26 or later for offline translation.";
const LANGUAGE_PACK_NOT_INSTALLED_ERROR: &str = "The offline language pack for this language pair is not installed. Download it in macOS System Settings -> General -> Language & Region -> Translation Languages.";
const UNSUPPORTED_PAIR_ERROR: &str = "macOS Translation does not support this language pair.";
const UNABLE_TO_IDENTIFY_ERROR: &str = "macOS Translation could not identify the source language.";
const NOTHING_TO_TRANSLATE_ERROR: &str = "There is no text to translate.";
const TRANSLATION_FAILED_ERROR: &str = "macOS Translation could not complete the request.";

const STATUS_OK: i32 = 0;
const STATUS_UNAVAILABLE_OS: i32 = 1;
const STATUS_NOT_INSTALLED: i32 = 2;
const STATUS_UNSUPPORTED_PAIR: i32 = 3;
const STATUS_UNABLE_TO_IDENTIFY: i32 = 4;
const STATUS_NOTHING_TO_TRANSLATE: i32 = 5;

const AVAILABILITY_INSTALLED: i32 = 0;
const AVAILABILITY_SUPPORTED: i32 = 1;
const AVAILABILITY_UNSUPPORTED: i32 = 2;
const AVAILABILITY_UNAVAILABLE_OS: i32 = 3;

unsafe extern "C" {
    fn altumflow_macos_translate(
        source_ptr: *const u8,
        source_len: usize,
        source_lang_ptr: *const u8,
        source_lang_len: usize,
        target_lang_ptr: *const u8,
        target_lang_len: usize,
        out_ptr: *mut *mut u8,
        out_len: *mut usize,
    ) -> i32;

    fn altumflow_macos_translation_free(ptr: *mut u8, len: usize);

    fn altumflow_macos_translation_availability(
        source_lang_ptr: *const u8,
        source_lang_len: usize,
        target_lang_ptr: *const u8,
        target_lang_len: usize,
    ) -> i32;
}

struct MacosTranslationProvider;

impl TranslationProvider for MacosTranslationProvider {
    fn id(&self) -> ProviderId {
        ProviderId("macos_translation")
    }

    fn name(&self) -> &'static str {
        "macOS Translation"
    }

    fn default_enabled(&self) -> bool {
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LanguagePackStatus {
    Installed,
    Supported,
    Unsupported,
    UnavailableOs,
}

fn language_code(language: Language) -> &'static str {
    match language {
        Language::English => "en",
        Language::Chinese => "zh-Hans",
        Language::Japanese => "ja",
        Language::Korean => "ko",
        Language::French => "fr",
        Language::German => "de",
    }
}

fn check_pair_availability(source: Language, target: Language) -> LanguagePackStatus {
    let source_code = language_code(source);
    let target_code = language_code(target);
    // SAFETY: Passes valid UTF-8 byte slices and lengths to the Swift bridge.
    let status = unsafe {
        altumflow_macos_translation_availability(
            source_code.as_ptr(),
            source_code.len(),
            target_code.as_ptr(),
            target_code.len(),
        )
    };
    match status {
        AVAILABILITY_INSTALLED => LanguagePackStatus::Installed,
        AVAILABILITY_SUPPORTED => LanguagePackStatus::Supported,
        AVAILABILITY_UNSUPPORTED => LanguagePackStatus::Unsupported,
        AVAILABILITY_UNAVAILABLE_OS => LanguagePackStatus::UnavailableOs,
        _ => LanguagePackStatus::Unsupported,
    }
}

type TranslateFn =
    Box<dyn Fn(&str, Option<&str>, &str) -> Result<String, TranslationError> + Send + Sync>;

struct MacosTranslationBackend {
    translate: TranslateFn,
}

impl MacosTranslationBackend {
    fn new() -> Self {
        Self {
            translate: Box::new(translate_via_framework),
        }
    }

    #[cfg(test)]
    fn with_translator(
        translate: impl Fn(&str, Option<&str>, &str) -> Result<String, TranslationError>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            translate: Box::new(translate),
        }
    }
}

impl TranslationBackend for MacosTranslationBackend {
    fn translate(
        &self,
        source: &str,
        source_language: Option<Language>,
        target: Language,
    ) -> Result<Translation, TranslationError> {
        let trimmed = source.trim();
        if trimmed.is_empty() {
            return Err(TranslationError::Runtime(NOTHING_TO_TRANSLATE_ERROR));
        }

        if source_language == Some(target) {
            return Ok(Translation {
                text: trimmed.to_owned(),
            });
        }

        let source_code = source_language.map(language_code);
        let target_code = language_code(target);
        let translated = (self.translate)(trimmed, source_code, target_code)?;
        let cleaned = translated.trim();
        if cleaned.is_empty() {
            return Err(TranslationError::Runtime(TRANSLATION_FAILED_ERROR));
        }
        Ok(Translation {
            text: cleaned.to_owned(),
        })
    }
}

fn translate_via_framework(
    source: &str,
    source_code: Option<&str>,
    target_code: &str,
) -> Result<String, TranslationError> {
    let (src_lang_ptr, src_lang_len) = match source_code {
        Some(code) => (code.as_ptr(), code.len()),
        None => (ptr::null(), 0),
    };

    let mut out_ptr: *mut u8 = ptr::null_mut();
    let mut out_len: usize = 0;

    // SAFETY: Passes valid UTF-8 pointers/lengths to the Swift bridge and frees the
    // Swift-allocated output buffer with `altumflow_macos_translation_free`.
    let status = unsafe {
        altumflow_macos_translate(
            source.as_ptr(),
            source.len(),
            src_lang_ptr,
            src_lang_len,
            target_code.as_ptr(),
            target_code.len(),
            &mut out_ptr,
            &mut out_len,
        )
    };

    let output = if !out_ptr.is_null() && out_len > 0 {
        // SAFETY: `out_ptr` points to `out_len` valid UTF-8 bytes allocated by the Swift bridge.
        let bytes = unsafe { slice::from_raw_parts(out_ptr, out_len) };
        let text = String::from_utf8(bytes.to_vec()).ok();
        // SAFETY: Releases the exact buffer allocated by `altumflow_macos_translate`.
        unsafe {
            altumflow_macos_translation_free(out_ptr, out_len);
        }
        text
    } else {
        None
    };

    match status {
        STATUS_OK => output.ok_or(TranslationError::Runtime(TRANSLATION_FAILED_ERROR)),
        STATUS_UNAVAILABLE_OS => Err(TranslationError::Runtime(UNAVAILABLE_OS_ERROR)),
        STATUS_NOT_INSTALLED => Err(TranslationError::Configuration(
            LANGUAGE_PACK_NOT_INSTALLED_ERROR,
        )),
        STATUS_UNSUPPORTED_PAIR => Err(TranslationError::Runtime(UNSUPPORTED_PAIR_ERROR)),
        STATUS_UNABLE_TO_IDENTIFY => Err(TranslationError::Runtime(UNABLE_TO_IDENTIFY_ERROR)),
        STATUS_NOTHING_TO_TRANSLATE => Err(TranslationError::Runtime(NOTHING_TO_TRANSLATE_ERROR)),
        _ => Err(TranslationError::Runtime(TRANSLATION_FAILED_ERROR)),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::translation::{
        Language, ProviderId, TranslationBackend, TranslationError, TranslationProvider,
    };

    #[test]
    fn provider_metadata_matches_macos_translation_contract() {
        assert_eq!(
            MACOS_TRANSLATION_PROVIDER.id(),
            ProviderId("macos_translation")
        );
        assert_eq!(MACOS_TRANSLATION_PROVIDER.name(), "macOS Translation");
        assert!(MACOS_TRANSLATION_PROVIDER.default_enabled());
        assert!(MACOS_TRANSLATION_PROVIDER.icon().is_none());
    }

    #[test]
    fn maps_languages_to_apple_bcp47_codes() {
        assert_eq!(language_code(Language::English), "en");
        assert_eq!(language_code(Language::Chinese), "zh-Hans");
        assert_eq!(language_code(Language::Japanese), "ja");
        assert_eq!(language_code(Language::Korean), "ko");
        assert_eq!(language_code(Language::French), "fr");
        assert_eq!(language_code(Language::German), "de");
    }

    #[test]
    fn translates_text_and_maps_missing_language_pack_as_configuration_error() {
        let seen = Arc::new(Mutex::new(Vec::<(String, Option<String>, String)>::new()));
        let seen_clone = seen.clone();
        let backend = MacosTranslationBackend::with_translator(move |text, src, dst| {
            seen_clone.lock().unwrap().push((
                text.to_owned(),
                src.map(str::to_owned),
                dst.to_owned(),
            ));
            match (text, src, dst) {
                ("Hello world", None, "zh-Hans") => Ok("  你好世界  ".into()),
                ("Missing pack", Some("en"), "ja") => Err(TranslationError::Configuration(
                    LANGUAGE_PACK_NOT_INSTALLED_ERROR,
                )),
                ("Blank output", Some("en"), "fr") => Ok("   \n\t ".into()),
                _ => Err(TranslationError::Runtime(UNSUPPORTED_PAIR_ERROR)),
            }
        });

        let result = backend
            .translate("  Hello world  ", None, Language::Chinese)
            .unwrap();
        assert_eq!(result.text, "你好世界");

        let same_lang = backend
            .translate("  Hello  ", Some(Language::English), Language::English)
            .unwrap();
        assert_eq!(same_lang.text, "Hello");

        let calls = seen.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(
            calls[0],
            ("Hello world".to_owned(), None, "zh-Hans".to_owned())
        );
        drop(calls);

        let missing = backend
            .translate("Missing pack", Some(Language::English), Language::Japanese)
            .err()
            .unwrap();
        assert!(missing.is_configuration());
        assert_eq!(missing.message(), LANGUAGE_PACK_NOT_INSTALLED_ERROR);

        let unsupported = backend
            .translate("Other", Some(Language::French), Language::Korean)
            .err()
            .unwrap();
        assert!(!unsupported.is_configuration());
        assert_eq!(unsupported.message(), UNSUPPORTED_PAIR_ERROR);

        assert_eq!(
            backend
                .translate("Blank output", Some(Language::English), Language::French)
                .err(),
            Some(TranslationError::Runtime(TRANSLATION_FAILED_ERROR))
        );

        assert_eq!(
            backend.translate("   \n\t ", None, Language::Chinese).err(),
            Some(TranslationError::Runtime(NOTHING_TO_TRANSLATE_ERROR))
        );
    }

    unsafe extern "C" {
        fn altumflow_macos_detect_source_candidates(
            source_ptr: *const u8,
            source_len: usize,
            target_lang_ptr: *const u8,
            target_lang_len: usize,
            out_ptr: *mut *mut u8,
            out_len: *mut usize,
        ) -> i32;
    }

    fn detect_candidates(text: &str, target: Language) -> Vec<String> {
        let target_code = language_code(target);
        let mut out_ptr: *mut u8 = ptr::null_mut();
        let mut out_len: usize = 0;
        let status = unsafe {
            altumflow_macos_detect_source_candidates(
                text.as_ptr(),
                text.len(),
                target_code.as_ptr(),
                target_code.len(),
                &mut out_ptr,
                &mut out_len,
            )
        };
        assert_eq!(status, STATUS_OK, "unexpected status for {text:?}: {status}");
        assert!(!out_ptr.is_null() && out_len > 0);
        let output = unsafe {
            let bytes = slice::from_raw_parts(out_ptr, out_len);
            let text = String::from_utf8(bytes.to_vec()).expect("valid UTF-8");
            altumflow_macos_translation_free(out_ptr, out_len);
            text
        };
        output.lines().map(str::to_owned).collect()
    }

    #[test]
    fn short_english_words_include_english_candidate_for_chinese_target() {
        for word in ["test", "auto", "menu", "hi", "cat", "dog", "plan"] {
            let candidates = detect_candidates(word, Language::Chinese);
            assert!(
                candidates.iter().any(|c| c == "en"),
                "expected 'en' in candidates for {word:?}, got {candidates:?}"
            );
        }
    }

    #[test]
    fn confident_non_english_sentences_do_not_fall_back_to_english() {
        assert_eq!(
            detect_candidates(
                "Bonjour tout le monde, comment allez-vous ?",
                Language::Chinese
            ),
            vec!["fr"]
        );
        assert_eq!(
            detect_candidates("Guten Tag, wie geht es Ihnen?", Language::Chinese),
            vec!["de"]
        );
    }

    #[test]
    fn same_language_text_returns_only_target_language_candidate() {
        let zh = detect_candidates("你好世界", Language::Chinese);
        assert_eq!(zh.len(), 1, "expected single candidate, got {zh:?}");
        assert!(
            zh[0].starts_with("zh"),
            "expected Chinese candidate, got {zh:?}"
        );

        let en = detect_candidates("This is clearly an English sentence.", Language::English);
        assert_eq!(en, vec!["en"]);
    }
}
