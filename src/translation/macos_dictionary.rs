use std::{ffi::c_void, ptr};

use super::{
    Language, ProviderId, Translation, TranslationBackend, TranslationError, TranslationProvider,
};

pub(crate) const MACOS_DICTIONARY_PROVIDER: MacosDictionaryProvider = MacosDictionaryProvider;
pub(crate) const NO_ENTRY_ERROR: &str = "No entry found in macOS Dictionary.";

const TRIM_CHARS: &[char] = &[
    ' ', '\t', '\n', '\r', '.', ',', '!', '?', ';', ':', '\'', '"', '(', ')', '[', ']', '{', '}',
    '“', '”', '‘', '’',
];

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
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
    fn DCSCopyTextDefinition(
        dictionary: DCSDictionaryRef,
        text_string: CFStringRef,
        range: CFRange,
    ) -> CFStringRef;
}

pub(crate) struct MacosDictionaryProvider;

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

type LookupFn = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;

pub(crate) struct MacosDictionaryBackend {
    lookup: LookupFn,
}

impl MacosDictionaryBackend {
    pub(crate) fn new() -> Self {
        Self {
            lookup: Box::new(lookup_system_dictionary),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_lookup(
        lookup: impl Fn(&str) -> Option<String> + Send + Sync + 'static,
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
        _source_language: Option<Language>,
        _target: Language,
    ) -> Result<Translation, TranslationError> {
        let cleaned = source.trim_matches(TRIM_CHARS);
        if cleaned.is_empty() {
            return Err(TranslationError::Runtime(NO_ENTRY_ERROR));
        }

        let Some(definition) = (self.lookup)(cleaned) else {
            return Err(TranslationError::Runtime(NO_ENTRY_ERROR));
        };
        let trimmed = definition.trim();
        if trimmed.is_empty() {
            return Err(TranslationError::Runtime(NO_ENTRY_ERROR));
        }

        Ok(Translation {
            text: trimmed.to_owned(),
        })
    }
}

pub(crate) fn lookup_system_dictionary(word: &str) -> Option<String> {
    if word.is_empty() {
        return None;
    }
    // SAFETY: Creates a valid UTF-8 `CFStringRef`, passes its exact UTF-16 `CFRange` to
    // `DCSCopyTextDefinition(NULL, ...)` (default active system dictionaries), extracts
    // the resulting definition as UTF-8, and releases both CoreFoundation objects.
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
        let cf_def = DCSCopyTextDefinition(ptr::null(), cf_text, range);
        CFRelease(cf_text);
        if cf_def.is_null() {
            return None;
        }
        let result = cf_string_to_rust(cf_def);
        CFRelease(cf_def);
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
        if !CFStringGetCString(cf_str, buffer.as_mut_ptr(), max_size, K_CF_STRING_ENCODING_UTF8) {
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
        assert_eq!(MACOS_DICTIONARY_PROVIDER.id(), ProviderId("macos_dictionary"));
        assert_eq!(MACOS_DICTIONARY_PROVIDER.name(), "macOS Dictionary");
        assert!(MACOS_DICTIONARY_PROVIDER.default_enabled());
        assert!(MACOS_DICTIONARY_PROVIDER.icon().is_none());
    }

    #[test]
    fn trims_punctuation_and_returns_lookup_definition_or_not_found() {
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_clone = seen.clone();
        let backend = MacosDictionaryBackend::with_lookup(move |word| {
            seen_clone.lock().unwrap().push(word.to_owned());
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
        assert_eq!(*seen.lock().unwrap(), vec!["hello"]);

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
    }

    #[test]
    fn system_lookup_handles_ascii_and_multibyte_terms_safely() {
        // Exercises the real CoreServices `DCSCopyTextDefinition` FFI path with both
        // ASCII and multi-byte UTF-16 surrogate pairs without crashing.
        let _ = lookup_system_dictionary("apple");
        let _ = lookup_system_dictionary("中文😀");
    }
}
