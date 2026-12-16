//! A local Piper process lives only as long as the popup's speech session.
#[cfg(native_piper)]
mod runtime;
#[cfg(not(native_piper))]
#[path = "python.rs"]
mod runtime;
pub use runtime::installed;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum EngineStatus {
    Missing,
    Installed,
    #[cfg(native_piper)]
    UpdateAvailable,
    #[cfg(native_piper)]
    UpdateRequired,
    #[cfg(native_piper)]
    Damaged,
}

struct EngineSetup {
    status: EngineStatus,
    detail: String,
    action: Option<&'static str>,
}

impl EngineSetup {
    fn missing() -> Self {
        Self {
            status: EngineStatus::Missing,
            detail: String::new(),
            action: Some("Install Piper"),
        }
    }
}

mod settings;
mod voices;

pub(super) use settings::PiperSettings;
pub use voices::{VOICES, Voice};

use std::{
    env,
    io::{self, Read, Write},
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use crate::speech::{Playback, SpeechBackend, SpeechCompletion, SpeechError, SpeechRequest};

const INSTALL: SpeechError = SpeechError::Configuration("Install Piper in Speech settings.");
const INTERRUPTED: SpeechError = SpeechError::Runtime("Piper playback was interrupted.");

pub fn install(root: &Path, cancel: &AtomicBool) -> Result<(), String> {
    runtime::install(root, cancel, |_| {})
}

pub fn data_dir() -> Option<PathBuf> {
    env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .map(|dir| dir.join("altumflow/piper"))
}

fn choose(request: &SpeechRequest) -> Result<Voice, SpeechError> {
    let language = request
        .language
        .unwrap_or_else(|| crate::speech::detect::language(&request.text));
    VOICES
        .iter()
        .copied()
        .find(|v| v.language == language && request.voice.as_deref().is_none_or(|id| id == v.id))
        .ok_or(SpeechError::Configuration(
            "Choose a Piper voice for the source language.",
        ))
}

struct Job {
    request: SpeechRequest,
    complete: SpeechCompletion,
    cancelled: Arc<AtomicBool>,
}

pub struct PiperBackend(mpsc::Sender<Job>);

impl PiperBackend {
    pub fn new(root: PathBuf) -> Result<Self, SpeechError> {
        let (tx, rx) = mpsc::channel::<Job>();
        thread::Builder::new()
            .name("piper".into())
            .spawn(move || {
                let mut engine: Option<Engine> = None;
                for job in rx {
                    if job.cancelled.load(Ordering::Acquire) {
                        continue;
                    }
                    let result = read_aloud(&root, &mut engine, &job);
                    if result.is_err() {
                        engine = None;
                    }
                    if !job.cancelled.load(Ordering::Acquire) {
                        (job.complete)(result);
                    }
                }
            })
            .map_err(|_| SpeechError::Runtime("Could not start the Piper worker."))?;
        Ok(Self(tx))
    }
}

fn read_aloud(root: &Path, engine: &mut Option<Engine>, job: &Job) -> Result<(), SpeechError> {
    let voice = choose(&job.request)?;
    if !voice.installed(root) {
        return Err(SpeechError::Configuration(voice.missing));
    }
    if engine.as_ref().is_none_or(|e| e.voice != voice) {
        *engine = None;
        *engine = Some(Engine::start(root, voice)?);
    }
    engine.as_mut().unwrap().play(job)
}

impl SpeechBackend for PiperBackend {
    fn speak(&mut self, request: SpeechRequest, complete: SpeechCompletion) -> Box<dyn Playback> {
        let cancelled = Arc::new(AtomicBool::new(false));
        if let Err(err) = self.0.send(Job {
            request,
            complete,
            cancelled: cancelled.clone(),
        }) {
            (err.0.complete)(Err(INTERRUPTED));
        }
        Box::new(PiperPlayback(cancelled))
    }
}

struct PiperPlayback(Arc<AtomicBool>);
impl Playback for PiperPlayback {
    fn stop(self: Box<Self>) {
        drop(self);
    }
}
impl Drop for PiperPlayback {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

struct Engine {
    voice: Voice,
    process: Child,
    socket: UnixStream,
}

impl Engine {
    fn start(root: &Path, voice: Voice) -> Result<Self, SpeechError> {
        let (socket, peer) = UnixStream::pair().map_err(|_| INTERRUPTED)?;
        socket
            .set_read_timeout(Some(Duration::from_millis(40)))
            .map_err(|_| INTERRUPTED)?;
        socket
            .set_write_timeout(Some(Duration::from_millis(40)))
            .map_err(|_| INTERRUPTED)?;
        let process = runtime::command(root)
            .arg(voice.model(root))
            .current_dir(root)
            .stdin(Stdio::from(OwnedFd::from(
                peer.try_clone().map_err(|_| INTERRUPTED)?,
            )))
            .stdout(Stdio::from(OwnedFd::from(peer)))
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| INSTALL)?;
        Ok(Self {
            voice,
            process,
            socket,
        })
    }

    fn play(&mut self, job: &Job) -> Result<(), SpeechError> {
        let rate = job
            .request
            .rate
            .filter(|r| r.is_finite() && *r > 0.0)
            .unwrap_or(1.0);
        let mut line = serde_json::json!({"text":job.request.text,"rate":rate}).to_string();
        line.push('\n');
        let mut input = line.as_bytes();
        let mut last_progress = Instant::now();
        // Poll both directions so cancellation also works during startup and synthesis.
        loop {
            if job.cancelled.load(Ordering::Acquire) {
                return Err(INTERRUPTED);
            }
            if last_progress.elapsed() > Duration::from_secs(120) {
                return Err(SpeechError::Runtime("Piper stopped responding."));
            }
            let mut reply = [0];
            let writing = !input.is_empty();
            let result = if writing {
                self.socket.write(input)
            } else {
                self.socket.read(&mut reply)
            };
            match result {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock
                            | io::ErrorKind::TimedOut
                            | io::ErrorKind::Interrupted
                    ) =>
                {
                    continue;
                }
                Err(_) | Ok(0) => return Err(INTERRUPTED),
                Ok(n) if writing => input = &input[n..],
                Ok(_) => match reply[0] {
                    b'.' => last_progress = Instant::now(),
                    b'D' => return Ok(()),
                    b'M' => {
                        return Err(SpeechError::Configuration(
                            "Re-download the Piper voice in Speech settings.",
                        ));
                    }
                    b'I' => {
                        return Err(SpeechError::Configuration(runtime::ERROR));
                    }
                    b'A' => {
                        return Err(SpeechError::Runtime(
                            "Piper could not open the audio device.",
                        ));
                    }
                    _ => return Err(SpeechError::Runtime("Piper could not read this text.")),
                },
            }
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Language;

    fn request(text: &str) -> SpeechRequest {
        SpeechRequest {
            text: text.to_owned(),
            language: None,
            rate: None,
            voice: None,
        }
    }

    #[test]
    fn selects_by_source_language_before_local_detection() {
        for (language, sample) in Language::ALL.into_iter().zip([
            "hi",
            "你好",
            "こんにちは",
            "안녕",
            "bonjour",
            "Guten Tag",
        ]) {
            assert_eq!(choose(&request(sample)).unwrap().language, language);
        }
        let mut reading = request("世界");
        reading.language = Some(Language::Japanese);
        assert_eq!(choose(&reading).unwrap().language, Language::Japanese);
        reading.voice = Some("en_US-lessac-medium".into());
        assert!(matches!(
            choose(&reading),
            Err(SpeechError::Configuration(_))
        ));
    }

    #[test]
    fn missing_voice_offers_configuration_without_starting_a_process() {
        let dir = tempfile::tempdir().unwrap();
        let mut backend = PiperBackend::new(dir.path().to_owned()).unwrap();
        let (tx, rx) = mpsc::channel();
        let _playing = backend.speak(request("Bonjour"), Box::new(move |r| tx.send(r).unwrap()));
        assert!(matches!(rx.recv_timeout(Duration::from_secs(3)).unwrap(),
            Err(SpeechError::Configuration(reason)) if reason.contains("French")));
    }

    #[test]
    fn dropping_or_stopping_the_handle_cancels_only_that_reading() {
        let (tx, rx) = mpsc::channel();
        let mut backend = PiperBackend(tx);
        let first = backend.speak(request("one"), Box::new(|_| panic!()));
        let second = backend.speak(request("two"), Box::new(|_| panic!()));
        let first_job = rx.recv().unwrap();
        let second_job = rx.recv().unwrap();
        first.stop();
        assert!(first_job.cancelled.load(Ordering::Acquire));
        assert!(!second_job.cancelled.load(Ordering::Acquire));
        drop(second);
        assert!(second_job.cancelled.load(Ordering::Acquire));
    }
}
