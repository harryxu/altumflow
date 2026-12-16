mod settings;

pub(super) use settings::provider_settings;

use std::{collections::HashMap, ffi::c_void, ptr};

use crate::translation::{
    Language, ProviderId, Translation, TranslationBackend, TranslationError, TranslationProvider,
};

const MACOS_DICTIONARY_PROVIDER: MacosDictionaryProvider = MacosDictionaryProvider;
const NO_ENTRY_ERROR: &str = "No entry found in macOS Dictionary.";
const UNSUPPORTED_PAIR_ERROR: &str =
    "No matching macOS Dictionary is available for this language pair.";

const TRIM_CHARS: &[char] = &[
    ' ', '\t', '\n', '\r', '.', ',', '!', '?', ';', ':', '\'', '"', '(', ')', '[', ']', '{', '}',
    '“', '”', '‘', '’',
];

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
type CFSetRef = *const c_void;
type CFAllocatorRef = *const c_void;
type DCSDictionaryRef = *const c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct CFRange {
    location: isize,
    length: isize,
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: CFTypeRef);
    fn CFSetGetCount(the_set: CFSetRef) -> isize;
    fn CFSetGetValues(the_set: CFSetRef, values: *mut *const c_void);
    fn CFStringCreateWithBytes(
        alloc: CFAllocatorRef,
        bytes: *const u8,
        num_bytes: isize,
        encoding: u32,
        is_external_representation: bool,
    ) -> CFStringRef;
    fn CFStringGetLength(the_string: CFStringRef) -> isize;
    fn CFStringGetMaximumSizeForEncoding(length: isize, encoding: u32) -> isize;
    fn CFStringGetCString(
        the_string: CFStringRef,
        buffer: *mut u8,
        buffer_size: isize,
        encoding: u32,
    ) -> bool;
}

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn DCSCopyAvailableDictionaries() -> CFSetRef;
    fn DCSDictionaryGetIdentifier(dictionary: DCSDictionaryRef) -> CFStringRef;
    fn DCSCopyTextDefinition(
        dictionary: DCSDictionaryRef,
        text_string: CFStringRef,
        range: CFRange,
    ) -> CFStringRef;
}

struct MacosDictionaryProvider;

impl TranslationProvider for MacosDictionaryProvider {
    fn id(&self) -> ProviderId {
        ProviderId("macos_dictionary")
    }

    fn name(&self) -> &'static str {
        "macOS Dictionary"
    }

    fn default_enabled(&self) -> bool {
        true
    }
}

type LookupFn = Box<dyn Fn(&str, &[&str]) -> Option<String> + Send + Sync>;

struct MacosDictionaryBackend {
    lookup: LookupFn,
}

impl MacosDictionaryBackend {
    fn new() -> Self {
        Self {
            lookup: Box::new(lookup_system_dictionary),
        }
    }

    #[cfg(test)]
    fn with_lookup(
        lookup: impl Fn(&str, &[&str]) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            lookup: Box::new(lookup),
        }
    }
}

impl TranslationBackend for MacosDictionaryBackend {
    fn translate(
        &self,
        source: &str,
        source_language: Option<Language>,
        target: Language,
    ) -> Result<Translation, TranslationError> {
        let cleaned = source.trim_matches(TRIM_CHARS);
        if cleaned.is_empty() {
            return Err(TranslationError::Runtime(NO_ENTRY_ERROR));
        }

        let dictionary_ids = dictionary_ids_for_pair(source_language, target, cleaned);
        if dictionary_ids.is_empty() {
            return Err(TranslationError::Runtime(UNSUPPORTED_PAIR_ERROR));
        }

        let Some(definition) = (self.lookup)(cleaned, &dictionary_ids) else {
            return Err(TranslationError::Runtime(NO_ENTRY_ERROR));
        };
        let formatted = format_definition(&definition);
        if formatted.is_empty() {
            return Err(TranslationError::Runtime(NO_ENTRY_ERROR));
        }

        Ok(Translation { text: formatted })
    }
}

fn format_definition(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.contains('\n') {
        return trimmed
            .lines()
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join("\n");
    }

    let mut out = String::with_capacity(trimmed.len() + 64);
    let mut rest = trimmed;

    while !rest.is_empty() {
        if !out.is_empty() && is_major_section_start(&out, rest) {
            trim_trailing_spaces(&mut out);
            ensure_blank_line(&mut out);
        }

        let Some(ch) = rest.chars().next() else {
            break;
        };

        if matches!(ch, '▸' | '•') {
            trim_trailing_spaces(&mut out);
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str("  ");
            out.push(ch);
            rest = rest[ch.len_utf8()..].trim_start_matches(' ');
            if !rest.is_empty() {
                out.push(' ');
            }
            continue;
        }

        if ('\u{2460}'..='\u{2473}').contains(&ch) {
            trim_trailing_spaces(&mut out);
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
            continue;
        }

        out.push(ch);
        rest = &rest[ch.len_utf8()..];
    }

    out.lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

fn trim_trailing_spaces(out: &mut String) {
    while out.ends_with(' ') {
        out.pop();
    }
}

fn ensure_blank_line(out: &mut String) {
    if out.ends_with("\n\n") {
        return;
    }
    if out.ends_with('\n') {
        out.push('\n');
    } else {
        out.push_str("\n\n");
    }
}

fn is_major_section_start(out: &str, rest: &str) -> bool {
    if !out.ends_with([' ', '\n']) {
        return false;
    }

    const HEADINGS: &[&str] = &[
        "PHRASES ",
        "DERIVATIVES ",
        "ORIGIN ",
        "USAGE ",
        "IDIOM ",
        "IDIOMS ",
        "PHRASAL VERBS ",
    ];
    if HEADINGS.iter().any(|heading| rest.starts_with(heading)) {
        return true;
    }

    // Lettered part-of-speech sections like "A. noun", "B. transitive verb".
    let bytes = rest.as_bytes();
    if bytes.len() >= 4 && (b'A'..=b'F').contains(&bytes[0]) && bytes[1] == b'.' && bytes[2] == b' '
    {
        let after = &rest[3..];
        const POS_PREFIXES: &[&str] = &[
            "noun",
            "verb",
            "transitive",
            "intransitive",
            "adjective",
            "adverb",
            "preposition",
            "conjunction",
            "pronoun",
            "exclamation",
            "determiner",
            "abbreviation",
            "idiom",
            "prefix",
            "suffix",
            "modal",
            "auxiliary",
        ];
        return POS_PREFIXES.iter().any(|pos| after.starts_with(pos));
    }

    false
}

fn dictionary_ids_for_pair(
    source_language: Option<Language>,
    target: Language,
    text: &str,
) -> Vec<&'static str> {
    if let Some(source) = source_language {
        return ids_for_explicit_pair(source, target).to_vec();
    }

    let mut ids = Vec::new();
    for candidate in infer_source_languages(text, target) {
        for &id in ids_for_explicit_pair(candidate, target) {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    ids
}

fn ids_for_explicit_pair(source: Language, target: Language) -> &'static [&'static str] {
    use Language::*;
    match (source, target) {
        (Chinese, English) | (English, Chinese) => &[
            "com.apple.dictionary.zh_CN-en.OCD",
            "com.apple.dictionary.zh_TW-en.DrEye",
            "com.apple.dictionary.zh_HK-en.idioms.cp",
        ],
        (Chinese, Japanese) | (Japanese, Chinese) => &["com.apple.dictionary.zhs-ja.Crown"],
        (Japanese, English) | (English, Japanese) => &["com.apple.dictionary.ja-en.WISDOM"],
        (Korean, English) | (English, Korean) => &["com.apple.dictionary.ko-en.NewAce"],
        (French, English) | (English, French) => &["com.apple.dictionary.OxfordFrench"],
        (German, English) | (English, German) => &["com.apple.dictionary.OxfordGerman"],
        (French, German) | (German, French) => &["com.apple.dictionary.fr-de.oup"],
        (English, English) => &[
            "com.apple.dictionary.NOAD",
            "com.apple.dictionary.ODE",
            "com.apple.dictionary.AppleDictionary",
        ],
        (Chinese, Chinese) => &[
            "com.apple.dictionary.zh_CN.SDCC",
            "com.apple.dictionary.zh_CN.idioms",
            "com.apple.dictionary.zh_TW.wn",
            "com.apple.dictionary.zh_HK.common",
        ],
        (Japanese, Japanese) => &["com.apple.dictionary.ja.Daijirin"],
        (Korean, Korean) => &["com.apple.dictionary.ko.NewAce"],
        (French, French) => &["com.apple.dictionary.fr.Multi"],
        (German, German) => &["com.apple.dictionary.de.DDDSI"],
        _ => &[],
    }
}

fn infer_source_languages(text: &str, target: Language) -> Vec<Language> {
    let mut has_hangul = false;
    let mut has_kana = false;
    let mut has_han = false;
    let mut has_latin = false;

    for ch in text.chars() {
        match ch {
            '\u{AC00}'..='\u{D7AF}' | '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}' => {
                has_hangul = true;
            }
            '\u{3040}'..='\u{309F}' | '\u{30A0}'..='\u{30FF}' => {
                has_kana = true;
            }
            '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' => {
                has_han = true;
            }
            c if c.is_ascii_alphabetic() || ('\u{00C0}'..='\u{024F}').contains(&c) => {
                has_latin = true;
            }
            _ => {}
        }
    }

    let mut candidates = Vec::new();
    if has_hangul {
        candidates.push(Language::Korean);
    }
    if has_kana {
        candidates.push(Language::Japanese);
    }
    if has_han {
        if target != Language::Chinese {
            candidates.push(Language::Chinese);
        }
        if target != Language::Japanese {
            candidates.push(Language::Japanese);
        }
        if candidates.is_empty() {
            candidates.push(Language::Chinese);
        }
    }
    if has_latin {
        for lang in [Language::English, Language::French, Language::German] {
            if lang != target {
                candidates.push(lang);
            }
        }
        if candidates.is_empty() {
            candidates.push(Language::English);
        }
    }
    if candidates.is_empty() {
        candidates.push(target);
    }
    candidates
}

fn lookup_system_dictionary(word: &str, ids: &[&str]) -> Option<String> {
    if word.is_empty() || ids.is_empty() {
        return None;
    }
    // SAFETY: Enumerates available macOS system dictionaries via `DCSCopyAvailableDictionaries`,
    // matches them by identifier in priority order, queries `DCSCopyTextDefinition` with the
    // exact UTF-16 `CFRange`, and releases all owned CoreFoundation objects.
    unsafe {
        let cf_text = CFStringCreateWithBytes(
            ptr::null(),
            word.as_ptr(),
            word.len() as isize,
            K_CF_STRING_ENCODING_UTF8,
            false,
        );
        if cf_text.is_null() {
            return None;
        }
        let range = CFRange {
            location: 0,
            length: CFStringGetLength(cf_text),
        };

        let available = DCSCopyAvailableDictionaries();
        let mut result = None;
        if !available.is_null() {
            let count = CFSetGetCount(available).max(0) as usize;
            let mut values = vec![ptr::null::<c_void>(); count];
            if count > 0 {
                CFSetGetValues(available, values.as_mut_ptr());
            }
            let mut by_id: HashMap<String, DCSDictionaryRef> = HashMap::with_capacity(count);
            for dict in values {
                if dict.is_null() {
                    continue;
                }
                let id_ref = DCSDictionaryGetIdentifier(dict);
                if !id_ref.is_null()
                    && let Some(id) = cf_string_to_rust(id_ref)
                {
                    by_id.insert(id, dict);
                }
            }
            for &id in ids {
                let Some(&dict) = by_id.get(id) else {
                    continue;
                };
                let cf_def = DCSCopyTextDefinition(dict, cf_text, range);
                if cf_def.is_null() {
                    continue;
                }
                let text = cf_string_to_rust(cf_def);
                CFRelease(cf_def);
                if text.as_deref().is_some_and(|s| !s.trim().is_empty()) {
                    result = text;
                    break;
                }
            }
            CFRelease(available);
        }

        CFRelease(cf_text);
        result
    }
}

unsafe fn cf_string_to_rust(cf_str: CFStringRef) -> Option<String> {
    unsafe {
        let len = CFStringGetLength(cf_str);
        if len <= 0 {
            return Some(String::new());
        }
        let max_size = CFStringGetMaximumSizeForEncoding(len, K_CF_STRING_ENCODING_UTF8) + 1;
        if max_size <= 0 {
            return None;
        }
        let mut buffer = vec![0u8; max_size as usize];
        if !CFStringGetCString(
            cf_str,
            buffer.as_mut_ptr(),
            max_size,
            K_CF_STRING_ENCODING_UTF8,
        ) {
            return None;
        }
        let nul = buffer.iter().position(|&b| b == 0).unwrap_or(buffer.len());
        String::from_utf8(buffer[..nul].to_vec()).ok()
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
    fn provider_metadata_matches_macos_dictionary_contract() {
        assert_eq!(
            MACOS_DICTIONARY_PROVIDER.id(),
            ProviderId("macos_dictionary")
        );
        assert_eq!(MACOS_DICTIONARY_PROVIDER.name(), "macOS Dictionary");
        assert!(MACOS_DICTIONARY_PROVIDER.default_enabled());
        assert!(MACOS_DICTIONARY_PROVIDER.icon().is_none());
    }

    #[test]
    fn trims_punctuation_and_returns_lookup_definition_or_not_found() {
        let seen = Arc::new(Mutex::new(Vec::<(String, Vec<String>)>::new()));
        let seen_clone = seen.clone();
        let backend = MacosDictionaryBackend::with_lookup(move |word, ids| {
            seen_clone.lock().unwrap().push((
                word.to_owned(),
                ids.iter().map(|s| (*s).to_owned()).collect(),
            ));
            match word {
                "hello" => Some("  hello | həˈləʊ | exclamation used as a greeting  ".into()),
                "blank" => Some("   \n\t ".into()),
                _ => None,
            }
        });

        let result = backend
            .translate("  \"hello!\" ", None, Language::Chinese)
            .unwrap();
        assert_eq!(
            result.text,
            "hello | həˈləʊ | exclamation used as a greeting"
        );
        let calls = seen.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "hello");
        assert_eq!(
            calls[0].1.first().map(String::as_str),
            Some("com.apple.dictionary.zh_CN-en.OCD")
        );
        drop(calls);

        assert_eq!(
            backend.translate("   ...  ", None, Language::Chinese).err(),
            Some(TranslationError::Runtime(NO_ENTRY_ERROR))
        );
        assert_eq!(
            backend.translate("blank", None, Language::English).err(),
            Some(TranslationError::Runtime(NO_ENTRY_ERROR))
        );
        assert_eq!(
            backend
                .translate("nonexistent", Some(Language::English), Language::Chinese)
                .err(),
            Some(TranslationError::Runtime(NO_ENTRY_ERROR))
        );
        assert_eq!(
            backend
                .translate("中文", Some(Language::Chinese), Language::German)
                .err(),
            Some(TranslationError::Runtime(UNSUPPORTED_PAIR_ERROR))
        );
    }

    #[test]
    fn selects_bilingual_dictionaries_for_language_pair_and_skips_monolingual() {
        let zh_to_en = dictionary_ids_for_pair(Some(Language::Chinese), Language::English, "中文");
        assert_eq!(
            zh_to_en.first().copied(),
            Some("com.apple.dictionary.zh_CN-en.OCD")
        );
        assert!(!zh_to_en.contains(&"com.apple.dictionary.zh_CN.SDCC"));

        let auto_zh_to_en = dictionary_ids_for_pair(None, Language::English, "中文");
        assert_eq!(
            auto_zh_to_en.first().copied(),
            Some("com.apple.dictionary.zh_CN-en.OCD")
        );
        assert!(!auto_zh_to_en.contains(&"com.apple.dictionary.zh_CN.SDCC"));

        let zh_to_ja = dictionary_ids_for_pair(Some(Language::Chinese), Language::Japanese, "中文");
        assert_eq!(zh_to_ja, vec!["com.apple.dictionary.zhs-ja.Crown"]);

        let unsupported =
            dictionary_ids_for_pair(Some(Language::Chinese), Language::German, "中文");
        assert!(unsupported.is_empty());
    }

    #[test]
    fn formats_flat_dictionary_definitions_into_readable_paragraphs() {
        let raw = "test | BrE tɛst, AmE tɛst | A. noun ① (examination, trial) 试验 shìyàn▸ to carry out a test 进行试验▸ a blood test 验血 ② (evaluation) 测验 cèyàn▸ an IQ test 智商测验 B. transitive verb ① 测试 cèshì PHRASES put to the test 经受考验";
        assert_eq!(
            format_definition(raw),
            concat!(
                "test | BrE tɛst, AmE tɛst |\n\n",
                "A. noun\n",
                "① (examination, trial) 试验 shìyàn\n",
                "  ▸ to carry out a test 进行试验\n",
                "  ▸ a blood test 验血\n",
                "② (evaluation) 测验 cèyàn\n",
                "  ▸ an IQ test 智商测验\n\n",
                "B. transitive verb\n",
                "① 测试 cèshì\n\n",
                "PHRASES put to the test 经受考验"
            )
        );

        let zh = "中文 Zhōnɡwén noun Chinese language▸ 学习中文 study Chinese ▸ 中文书刊 Chinese books and magazines";
        assert_eq!(
            format_definition(zh),
            concat!(
                "中文 Zhōnɡwén noun Chinese language\n",
                "  ▸ 学习中文 study Chinese\n",
                "  ▸ 中文书刊 Chinese books and magazines"
            )
        );
    }

    #[test]
    fn system_lookup_handles_ascii_and_multibyte_terms_safely() {
        // Exercises the real CoreServices `DCSCopyAvailableDictionaries` + `DCSCopyTextDefinition`
        // FFI path with both ASCII and multi-byte UTF-16 surrogate pairs without crashing.
        let ids = dictionary_ids_for_pair(Some(Language::Chinese), Language::English, "中文");
        let _ = lookup_system_dictionary("apple", &ids);
        let _ = lookup_system_dictionary("中文😀", &ids);
    }
}
