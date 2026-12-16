//! One native synthesizer per popup session, with a separate handle for each utterance.
mod settings;
pub(super) use settings::{ID, provider};

use std::{ffi::c_void, ptr::NonNull};

use crate::speech::{
    Language, Playback, SpeechBackend, SpeechCompletion, SpeechError, SpeechRequest,
};

unsafe extern "C" {
    fn altumflow_speech_create() -> NonNull<c_void>;
    fn altumflow_speech_release(engine: NonNull<c_void>);
    fn altumflow_speech_speak(
        engine: NonNull<c_void>,
        text: *const u8,
        text_len: usize,
        language: *const u8,
        language_len: usize,
        voice: *const u8,
        voice_len: usize,
        rate: f32,
        context: *mut c_void,
        complete: unsafe extern "C" fn(*mut c_void, i32),
    ) -> NonNull<c_void>;
    fn altumflow_speech_cancel(playback: NonNull<c_void>);
}

pub struct MacosSpeechBackend {
    engine: NonNull<c_void>,
    rate: f32,
}

impl MacosSpeechBackend {
    pub fn new(rate: f32) -> Self {
        Self {
            // SAFETY: Swift returns a retained session. Drop releases it exactly once.
            engine: unsafe { altumflow_speech_create() },
            rate,
        }
    }
}

impl Drop for MacosSpeechBackend {
    fn drop(&mut self) {
        // SAFETY: This is the sole owner of the retained session.
        unsafe { altumflow_speech_release(self.engine) };
    }
}

fn voice_language(language: Language) -> &'static str {
    match language {
        Language::English => "en-US",
        Language::Chinese => "zh-CN",
        Language::Japanese => "ja-JP",
        Language::Korean => "ko-KR",
        Language::French => "fr-FR",
        Language::German => "de-DE",
    }
}

impl SpeechBackend for MacosSpeechBackend {
    fn speak(&mut self, request: SpeechRequest, complete: SpeechCompletion) -> Box<dyn Playback> {
        let language = request.language.map(voice_language).unwrap_or_default();
        let voice = request.voice.as_deref().unwrap_or_default();
        let context = Box::into_raw(Box::new(complete)).cast();
        // SAFETY: Swift copies the UTF-8 slices before returning, then calls
        // completed exactly once, including when the playback handle is dropped.
        let playback = unsafe {
            altumflow_speech_speak(
                self.engine,
                request.text.as_ptr(),
                request.text.len(),
                language.as_ptr(),
                language.len(),
                voice.as_ptr(),
                voice.len(),
                request.rate.unwrap_or(self.rate),
                context,
                completed,
            )
        };
        Box::new(MacosPlayback(playback))
    }
}

unsafe extern "C" fn completed(context: *mut c_void, status: i32) {
    // SAFETY: The callback takes back the boxed completion allocated in speak.
    let complete = unsafe { Box::from_raw(context.cast::<SpeechCompletion>()) };
    complete(match status {
        0 => Ok(()),
        1 => Err(SpeechError::Configuration(
            "No matching voice. Install a voice for the source language in macOS System Settings > Accessibility > Read & Speak.",
        )),
        _ => Err(SpeechError::Runtime(
            "macOS could not finish reading the text.",
        )),
    });
}

struct MacosPlayback(NonNull<c_void>);

impl Playback for MacosPlayback {
    fn stop(self: Box<Self>) {
        drop(self);
    }
}

impl Drop for MacosPlayback {
    fn drop(&mut self) {
        // SAFETY: Consume this request's retained handle, even after normal completion.
        unsafe { altumflow_speech_cancel(self.0) };
    }
}
