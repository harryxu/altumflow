//! One background worker per active popup. Only completed requests can reuse a connection.
mod audio;
mod client;
mod settings;
pub mod voices;

use std::{
    collections::HashMap,
    thread,
    time::{Duration, Instant},
};

use async_channel::{Receiver, Sender};
use smol::future::or;

use crate::speech::{
    Language, Playback, SpeechBackend, SpeechCompletion, SpeechError, SpeechRequest, detect,
};
use audio::AudioPlayer;
use client::Synthesis;
pub use client::fetch_voices;
pub(super) use settings::provider;

const WORKER: SpeechError = SpeechError::Runtime("Could not start Microsoft Edge TTS.");
const INVALID_VOICE: SpeechError =
    SpeechError::Configuration("Choose an Edge voice for the source language.");

pub struct EdgeBackend {
    jobs: Sender<Job>,
    // Dropping the backend must also interrupt a pending read if its handle outlives the session.
    _shutdown: Sender<()>,
}

struct Job {
    request: SpeechRequest,
    complete: SpeechCompletion,
    cancel: Receiver<()>,
}

struct EdgePlayback(Sender<()>);

impl Playback for EdgePlayback {
    fn stop(self: Box<Self>) {
        self.0.close();
    }
}

impl SpeechBackend for EdgeBackend {
    fn speak(&mut self, request: SpeechRequest, complete: SpeechCompletion) -> Box<dyn Playback> {
        // Dropping the only sender also wakes the cancellation branch.
        let (stop, cancel) = async_channel::bounded(1);
        if let Err(err) = self.jobs.try_send(Job {
            request,
            complete,
            cancel,
        }) {
            (err.into_inner().complete)(Err(WORKER));
        }
        Box::new(EdgePlayback(stop))
    }
}

impl EdgeBackend {
    pub fn new(voices: HashMap<Language, String>, rate: f32) -> Result<Self, SpeechError> {
        let (jobs, rx) = async_channel::unbounded();
        let (shutdown, closed) = async_channel::bounded(1);
        thread::Builder::new()
            .name("edge-speech".into())
            .spawn(move || smol::block_on(cancellable(&closed, run(rx, voices, rate))))
            .map_err(|_| WORKER)?;
        Ok(Self {
            jobs,
            _shutdown: shutdown,
        })
    }
}

async fn run(jobs: Receiver<Job>, voices: HashMap<Language, String>, rate: f32) {
    let mut connection = None;
    let mut player: Option<AudioPlayer> = None;
    let mut last_use = Instant::now();
    while let Ok(job) = jobs.recv().await {
        let read = async {
            let (voice, speed) = select(&job.request, &voices, rate)?;
            for part in parts(&job.request.text) {
                // Prepare at most one more segment while the previous one plays.
                if let Some(output) = &player {
                    output.wait_for_queue(1).await?;
                }
                if connection.is_none() || last_use.elapsed() > Duration::from_secs(20) {
                    connection = Some(client::connect().await?);
                }
                let client = connection.as_mut().unwrap();
                let audio = client.synthesize(&escape(part), voice, speed).await?;
                last_use = Instant::now();
                let output = match &player {
                    Some(output) => output,
                    None => player.insert(AudioPlayer::open()?),
                };
                output.append(audio)?;
            }
            if let Some(output) = &player {
                output.wait_for_queue(0).await?;
            }
            Ok(())
        };
        let outcome = cancellable(&job.cancel, read).await;
        if outcome != Some(Ok(())) {
            // A cancelled turn may leave unread audio frames on the socket.
            connection = None;
            player = None;
        }
        if let Some(result) = outcome {
            (job.complete)(result);
        }
    }
}

async fn cancellable<T>(cancel: &Receiver<()>, read: impl Future<Output = T>) -> Option<T> {
    or(
        async {
            let _ = cancel.recv().await;
            None
        },
        async { Some(read.await) },
    )
    .await
}

fn select<'a>(
    request: &'a SpeechRequest,
    voices: &'a HashMap<Language, String>,
    rate: f32,
) -> Result<(&'a str, i32), SpeechError> {
    let language = request
        .language
        .unwrap_or_else(|| detect::language(&request.text));
    let voice = request
        .voice
        .as_deref()
        .or_else(|| voices.get(&language).map(String::as_str))
        .unwrap_or(voices::built_in(language)[0]);
    if !voices::matches(language, voice) {
        return Err(INVALID_VOICE);
    }
    let speed = request
        .rate
        .filter(|r| r.is_finite() && *r > 0.0)
        .unwrap_or(rate);
    Ok((
        voice,
        ((speed - 1.) * 100.).round().clamp(-75., 100.) as i32,
    ))
}

// Bound startup latency and buffer size. Split before escaping to keep XML entities intact.
fn parts(mut text: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        text = text.trim_start();
        if text.is_empty() {
            return None;
        }
        let end = match text.char_indices().nth(240) {
            None => text.len(),
            Some((limit, _)) => {
                let prefix = &text[..limit];
                let boundary = |c: char| c.is_whitespace() || ".!?。！？；，".contains(c);
                prefix
                    .rmatch_indices(boundary)
                    .next()
                    .map_or(limit, |(i, c)| i + c.len())
            }
        };
        let (part, rest) = text.split_at(end);
        text = rest;
        Some(part)
    })
}

fn escape(text: &str) -> String {
    // msedge-tts inserts the supplied string directly into an SSML text node.
    let mut xml = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => xml.push_str("&amp;"),
            '<' => xml.push_str("&lt;"),
            '>' => xml.push_str("&gt;"),
            '\u{fffe}' | '\u{ffff}' => xml.push(' '),
            c if c.is_control() => xml.push(' '),
            c => xml.push(c),
        }
    }
    xml
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(text: &str) -> SpeechRequest {
        SpeechRequest {
            text: text.into(),
            language: None,
            voice: None,
            rate: None,
        }
    }

    #[test]
    fn chooses_language_voice_and_rate_before_connecting() {
        let saved = HashMap::from([(Language::Chinese, "zh-CN-YunxiNeural".into())]);
        let mut req = request("世界");
        assert_eq!(select(&req, &saved, 0.75), Ok(("zh-CN-YunxiNeural", -25)));
        req.language = Some(Language::Japanese);
        req.rate = Some(1.25);
        assert_eq!(select(&req, &saved, 1.), Ok(("ja-JP-NanamiNeural", 25)));
        req.voice = Some("ja-JP-KeitaNeural".into());
        assert_eq!(select(&req, &saved, 1.), Ok(("ja-JP-KeitaNeural", 25)));
        req.voice = Some("en-US-JennyNeural".into());
        assert_eq!(select(&req, &saved, 1.), Err(INVALID_VOICE));
    }

    #[test]
    fn splits_utf8_before_escaping_ssml() {
        assert_eq!(escape("A&B\u{0}<tag>"), "A&amp;B &lt;tag&gt;");
        let text = format!("{}&<{}", "你".repeat(239), "🐱".repeat(260));
        let segments: Vec<_> = parts(&text).collect();
        assert!(segments.iter().all(|part| part.chars().count() <= 240));
        assert_eq!(segments.len(), 3);
        assert_eq!(
            segments.into_iter().map(escape).collect::<String>(),
            escape(&text)
        );
        assert!(parts(" \n").next().is_none());
    }

    #[test]
    fn cancelled_requests_do_not_start_or_finish_network_work() {
        smol::block_on(async {
            let (tx, rx) = async_channel::bounded(1);
            let handle = Box::new(EdgePlayback(tx));
            handle.stop();
            assert_eq!(
                cancellable(&rx, async { panic!("started a cancelled request") }).await,
                None::<()>
            );
            let (tx, rx) = async_channel::bounded(1);
            let handle = EdgePlayback(tx);
            let reading = async {
                drop(handle);
                std::future::pending::<()>().await
            };
            assert!(cancellable(&rx, reading).await.is_none());
        });
    }

    #[test]
    fn invalid_voice_completes_with_configuration_error_without_network() {
        let mut backend = EdgeBackend::new(HashMap::new(), 1.).unwrap();
        let mut req = request("Hi");
        req.voice = Some("invalid".into());
        let (tx, rx) = std::sync::mpsc::channel();
        let _playing = backend.speak(req, Box::new(move |result| tx.send(result).unwrap()));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(3)).unwrap(),
            Err(INVALID_VOICE)
        );
    }
}
