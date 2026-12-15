//! On-demand playback of the current source text, independent of translation.

use crate::Language;

pub mod settings;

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

pub trait SpeechBackend: Send + Sync {
    /// Return immediately. Initialize the engine and synthesize off the UI thread.
    /// Call completion on success or failure, including missing voices.
    /// Cancellation may race with completion, so ignore results from stopped requests.
    /// Never forward the text to another service as a fallback.
    fn speak(&self, request: SpeechRequest, completion: SpeechCompletion) -> Box<dyn Playback>;
}

/// Controls only this request. Stop on edits, source language changes,
/// replacement selections and popup close. Dropping the handle must also stop it.
pub trait Playback {
    fn stop(self: Box<Self>);
}
