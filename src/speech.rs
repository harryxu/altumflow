//! On-demand playback of the current source text, independent of translation.

use crate::Language;

mod detect;
pub mod providers;
pub mod settings;

// Keep existing backend imports working for library callers.
#[cfg(target_os = "macos")]
pub use providers::macos;
pub use providers::{edge, piper};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SpeechProviderId(pub &'static str);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpeechProvider {
    pub id: SpeechProviderId,
    pub name: &'static str,
}

pub struct SpeechRequest {
    /// Snapshot of the editor at click time, including unsubmitted edits.
    pub text: String,
    /// Explicit source language, otherwise a detection for this exact text.
    /// For None, detect locally and use English if ambiguous. Never wait for translation.
    pub language: Option<Language>,
    /// Provider-specific voice. None uses the provider default.
    pub voice: Option<String>,
    /// Speed multiplier, with 1.0 representing normal speed.
    pub rate: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeechError {
    /// Show the reason and an action that opens Speech settings.
    Configuration(&'static str),
    /// Report a playback failure without changing providers or retrying.
    Runtime(&'static str),
}

/// A single terminal result for one request. May run on a worker thread.
pub type SpeechCompletion = Box<dyn FnOnce(Result<(), SpeechError>) + Send>;

/// One backend belongs to one popup session. Keep the engine, model and any
/// worker handles here. Dropping the backend must shut down its workers.
pub trait SpeechBackend {
    /// Return immediately. Initialize the engine and synthesize off the UI thread.
    /// Call completion on success or failure, including missing voices.
    /// Cancellation may race with completion, so ignore results from stopped requests.
    /// Never forward the text to another service as a fallback.
    fn speak(&mut self, request: SpeechRequest, completion: SpeechCompletion) -> Box<dyn Playback>;
}

/// Controls only this request. Stop on edits, source language changes,
/// replacement selections and popup close. Dropping the handle must also stop it.
pub trait Playback {
    fn stop(self: Box<Self>);
}

/// Owns a popup's engine across requests. Never store this in application settings.
pub struct SpeechSession {
    backend: Box<dyn SpeechBackend>,
    playback: Option<Box<dyn Playback>>,
}

impl SpeechSession {
    pub fn new(backend: impl SpeechBackend + 'static) -> Self {
        Self {
            backend: Box::new(backend),
            playback: None,
        }
    }

    /// Each request has its own receiver. Discard it on cancellation so late
    /// callbacks cannot affect a subsequent request.
    pub fn speak(
        &mut self,
        request: SpeechRequest,
    ) -> impl Future<Output = Result<(), SpeechError>> + use<> {
        self.stop();
        let (done, result) = async_channel::bounded(1);
        self.playback = Some(self.backend.speak(
            request,
            Box::new(move |outcome| {
                let _ = done.try_send(outcome);
            }),
        ));
        async move {
            result
                .recv()
                .await
                .unwrap_or(Err(SpeechError::Runtime("Playback interrupted.")))
        }
    }

    /// Release a completed request while keeping the engine ready for replay.
    pub fn finish(&mut self) {
        self.playback = None;
    }

    pub fn stop(&mut self) {
        if let Some(playback) = self.playback.take() {
            playback.stop();
        }
    }
}

impl Drop for SpeechSession {
    fn drop(&mut self) {
        self.stop();
    }
}
