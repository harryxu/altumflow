use std::collections::HashMap;

use super::{Language, MAX_SOURCE_BYTES, ProviderId, Translation, TranslationError};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RequestId(u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranslationRequest {
    pub id: RequestId,
    pub provider: ProviderId,
    pub text: String,
    pub source_language: Option<Language>,
    pub target_language: Language,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TranslationStatus {
    #[default]
    Empty,
    Loading(RequestId),
    Ready(String),
    Failed(TranslationError),
}

/// Platform- and UI-independent translation workflow state machine (ADR 0004).
///
/// Owns source text revision/dirty state, language pair semantics, per-provider
/// request statuses, and monotonic request IDs that reject stale responses (ADR 0003).
pub struct TranslationWorkflow {
    source_text: String,
    source_dirty: bool,
    source_revision: usize,
    capture_error: Option<String>,
    source_language: Option<Language>,
    target_language: Language,
    next_request_id: u64,
    statuses: HashMap<ProviderId, TranslationStatus>,
}

impl TranslationWorkflow {
    pub fn new(source_language: Option<Language>, target_language: Language) -> Self {
        Self {
            source_text: String::new(),
            source_dirty: false,
            source_revision: 0,
            capture_error: None,
            source_language,
            target_language,
            next_request_id: 0,
            statuses: HashMap::new(),
        }
    }

    pub fn source_language(&self) -> Option<Language> {
        self.source_language
    }

    pub fn target_language(&self) -> Language {
        self.target_language
    }

    pub fn source_revision(&self) -> usize {
        self.source_revision
    }

    pub fn capture_error(&self) -> Option<&str> {
        self.capture_error.as_deref()
    }

    pub fn status(&self, provider: ProviderId) -> &TranslationStatus {
        self.statuses
            .get(&provider)
            .unwrap_or(&TranslationStatus::Empty)
    }

    pub fn replace_source(
        &mut self,
        source: Result<Option<String>, String>,
        expanded_providers: &[ProviderId],
    ) -> (&str, Vec<TranslationRequest>) {
        self.source_revision += 1;
        self.capture_error = None;
        self.source_text = match source {
            Ok(text) => text.unwrap_or_default(),
            Err(error) => {
                self.capture_error = Some(error);
                String::new()
            }
        };
        self.source_dirty = false;
        self.statuses.clear();
        let requests = self.dispatch_all(expanded_providers);
        (self.source_text.as_str(), requests)
    }

    pub fn mark_source_edited(&mut self, text: String) {
        self.source_text = text;
        self.capture_error = None;
        self.source_dirty = true;
        self.source_revision += 1;
    }

    pub fn submit(&mut self, expanded_providers: &[ProviderId]) -> (bool, Vec<TranslationRequest>) {
        if self.source_text.len() > MAX_SOURCE_BYTES {
            return (false, Vec::new());
        }
        let cleared = std::mem::take(&mut self.source_dirty);
        if cleared {
            self.statuses.clear();
        }
        (cleared, self.dispatch_all(expanded_providers))
    }

    pub fn set_languages(
        &mut self,
        source: Option<Language>,
        target: Language,
        expanded_providers: &[ProviderId],
    ) -> (bool, Vec<TranslationRequest>) {
        if (self.source_language, self.target_language) == (source, target) {
            return (false, Vec::new());
        }
        self.source_language = source;
        self.target_language = target;
        if self.source_dirty {
            return (true, Vec::new());
        }
        self.statuses.clear();
        (true, self.dispatch_all(expanded_providers))
    }

    pub fn swap_languages(
        &mut self,
        expanded_providers: &[ProviderId],
    ) -> Option<(Option<Language>, Language, Vec<TranslationRequest>)> {
        let previous_source = self.source_language?;
        self.source_language = Some(self.target_language);
        self.target_language = previous_source;
        self.statuses.clear();
        let (_, requests) = self.submit(expanded_providers);
        Some((self.source_language, self.target_language, requests))
    }

    pub fn on_provider_expanded(&mut self, provider: ProviderId) -> Option<TranslationRequest> {
        if matches!(
            self.statuses.get(&provider),
            None | Some(TranslationStatus::Empty | TranslationStatus::Failed(_))
        ) {
            self.dispatch_provider(provider)
        } else {
            None
        }
    }

    pub fn on_provider_changed(
        &mut self,
        provider: ProviderId,
        should_translate: bool,
    ) -> Option<TranslationRequest> {
        self.statuses.remove(&provider);
        if should_translate {
            self.dispatch_provider(provider)
        } else {
            None
        }
    }

    /// Applies an asynchronous translation result only if its `RequestId` still
    /// matches the active loading request for `provider`.
    pub fn complete_request(
        &mut self,
        provider: ProviderId,
        request_id: RequestId,
        result: Result<Translation, TranslationError>,
    ) -> bool {
        if self.statuses.get(&provider) != Some(&TranslationStatus::Loading(request_id)) {
            return false;
        }
        let next = match result {
            Ok(translated) => TranslationStatus::Ready(translated.text),
            Err(error) => TranslationStatus::Failed(error),
        };
        self.statuses.insert(provider, next);
        true
    }

    pub fn copyable_translation(
        &self,
        ordered_expanded_providers: impl IntoIterator<Item = ProviderId>,
    ) -> Option<&str> {
        ordered_expanded_providers
            .into_iter()
            .find_map(|provider| match self.statuses.get(&provider) {
                Some(TranslationStatus::Ready(text)) if !text.is_empty() => Some(text.as_str()),
                _ => None,
            })
    }

    fn dispatch_all(&mut self, providers: &[ProviderId]) -> Vec<TranslationRequest> {
        providers
            .iter()
            .filter_map(|&provider| self.dispatch_provider(provider))
            .collect()
    }

    fn dispatch_provider(&mut self, provider: ProviderId) -> Option<TranslationRequest> {
        let trimmed = self.source_text.trim();
        if self.source_dirty || trimmed.is_empty() || self.source_text.len() > MAX_SOURCE_BYTES {
            return None;
        }
        self.next_request_id += 1;
        let id = RequestId(self.next_request_id);
        self.statuses.insert(provider, TranslationStatus::Loading(id));
        Some(TranslationRequest {
            id,
            provider,
            text: trimmed.to_owned(),
            source_language: self.source_language,
            target_language: self.target_language,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::translation::{clamp_paste_str, overflow_removal_range};

    const A: ProviderId = ProviderId("a");
    const B: ProviderId = ProviderId("b");

    #[test]
    fn stale_response_cannot_overwrite_newer_source() {
        let mut wf = TranslationWorkflow::new(Some(Language::English), Language::Chinese);
        let (_, first) = wf.replace_source(Ok(Some("first".into())), &[A]);
        assert_eq!(first.len(), 1);
        let first_id = first[0].id;

        let (_, second) = wf.replace_source(Ok(Some("second".into())), &[A]);
        assert_eq!(second.len(), 1);
        let second_id = second[0].id;
        assert_ne!(first_id, second_id);

        assert!(!wf.complete_request(
            A,
            first_id,
            Ok(Translation {
                text: "stale".into()
            })
        ));
        assert_eq!(wf.status(A), &TranslationStatus::Loading(second_id));

        assert!(wf.complete_request(
            A,
            second_id,
            Ok(Translation {
                text: "fresh".into()
            })
        ));
        assert_eq!(wf.status(A), &TranslationStatus::Ready("fresh".into()));
    }

    #[test]
    fn dirty_source_suppresses_language_change_but_swap_submits() {
        let mut wf = TranslationWorkflow::new(Some(Language::English), Language::Chinese);
        wf.mark_source_edited("draft".into());

        let (changed, requests) = wf.set_languages(Some(Language::English), Language::Japanese, &[A]);
        assert!(changed);
        assert!(requests.is_empty());

        let (new_source, new_target, swap_requests) = wf.swap_languages(&[A]).unwrap();
        assert_eq!(new_source, Some(Language::Japanese));
        assert_eq!(new_target, Language::English);
        assert_eq!(swap_requests.len(), 1);
        assert_eq!(swap_requests[0].text, "draft");
    }

    #[test]
    fn expand_retries_failed_and_skips_ready_or_loading() {
        let mut wf = TranslationWorkflow::new(None, Language::Chinese);
        let (_, reqs) = wf.replace_source(Ok(Some("hello".into())), &[A]);
        assert!(wf.on_provider_expanded(A).is_none());

        assert!(wf.complete_request(A, reqs[0].id, Err(TranslationError::Runtime("timeout"))));
        let retry = wf.on_provider_expanded(A).expect("failed provider should retry");
        assert!(wf.complete_request(
            A,
            retry.id,
            Ok(Translation {
                text: "你好".into()
            })
        ));
        assert!(wf.on_provider_expanded(A).is_none());

        // Collapsed provider B translates lazily when expanded.
        let lazy = wf.on_provider_expanded(B).expect("empty provider should translate");
        assert_eq!(lazy.provider, B);
        assert_eq!(lazy.text, "hello");
    }

    #[test]
    fn provider_changed_invalidates_and_retranslates_only_when_expanded() {
        let mut wf = TranslationWorkflow::new(None, Language::Chinese);
        let (_, reqs) = wf.replace_source(Ok(Some("hi".into())), &[A]);
        assert!(wf.complete_request(
            A,
            reqs[0].id,
            Ok(Translation {
                text: "嗨".into()
            })
        ));

        let next = wf.on_provider_changed(A, true).expect("expanded provider should retranslate");
        assert_eq!(wf.status(A), &TranslationStatus::Loading(next.id));

        assert!(wf.on_provider_changed(A, false).is_none());
        assert_eq!(wf.status(A), &TranslationStatus::Empty);
    }

    #[test]
    fn copyable_translation_follows_provider_order_and_skips_empty() {
        let mut wf = TranslationWorkflow::new(None, Language::Chinese);
        let (_, reqs) = wf.replace_source(Ok(Some("hi".into())), &[A, B]);
        assert!(wf.complete_request(
            A,
            reqs[0].id,
            Ok(Translation {
                text: String::new()
            })
        ));
        assert!(wf.complete_request(
            B,
            reqs[1].id,
            Ok(Translation {
                text: "你好".into()
            })
        ));
        assert_eq!(wf.copyable_translation([A, B]), Some("你好"));
        assert_eq!(wf.copyable_translation([A]), None);
    }

    #[test]
    fn utf8_clamping_preserves_char_boundaries_and_avoids_underflow() {
        // "你好" is 6 bytes (3 bytes per char); with 4 bytes available only "你" fits.
        assert_eq!(clamp_paste_str("你好", 10, 0, 14), "你");
        // Defends against selected_len > current_len without panicking.
        assert_eq!(clamp_paste_str("abc", 2, 5, 2), "ab");
        // Overflow removal never splits a multibyte char.
        let text = "a你b"; // 1 + 3 + 1 = 5 bytes
        let range = overflow_removal_range(text, text.len(), 3).unwrap();
        let mut trimmed = text.to_owned();
        trimmed.replace_range(range, "");
        assert!(trimmed.len() <= 3);
        assert_eq!(trimmed, "a");
    }
}
