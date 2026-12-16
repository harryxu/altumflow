//! A local Piper process lives only as long as the popup's speech session.
mod voices;
pub use voices::{VOICES, Voice};

use std::{
    env, fs,
    io::{self, Read, Write},
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use super::{Language, Playback, SpeechBackend, SpeechCompletion, SpeechError, SpeechRequest};

const INSTALL: SpeechError = SpeechError::Configuration("Install Piper in Speech settings.");
const INTERRUPTED: SpeechError = SpeechError::Runtime("Piper playback was interrupted.");
const WORKER: &str = include_str!("piper/worker.py");

pub fn data_dir() -> Option<PathBuf> {
    env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .map(|dir| dir.join("altumflow/piper"))
}

fn python(root: &Path) -> PathBuf {
    root.join("runtime/bin/python3")
}

pub fn installed(root: &Path) -> bool {
    python(root).is_file() && root.join("runtime/ready").is_file()
}

pub fn install(root: &Path, cancel: &AtomicBool) -> Result<(), String> {
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let uv = env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".local/bin/uv"))
        .into_iter()
        .chain([
            PathBuf::from("/opt/homebrew/bin/uv"),
            PathBuf::from("/usr/local/bin/uv"),
        ])
        .find(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("uv"));
    let runtime = root.join("runtime");
    let reinstall = python(root).is_file();
    if !reinstall {
        let mut create = Command::new(&uv);
        create
            .args(["--no-config", "venv", "--python", "3.11"])
            .arg(&runtime);
        voices::run(
            &mut create,
            cancel,
            || {},
            "Could not create the Piper environment. Install uv and retry.",
        )?;
    }
    let mut install = Command::new(uv);
    install
        .env("UV_HTTP_TIMEOUT", "180")
        .args(["--no-config", "pip", "install", "--python"])
        .arg(python(root))
        .args([
            "--only-binary",
            ":all:",
            "piper-tts[ja]==1.9.2",
            "sounddevice==0.5.3",
        ]);
    // An interrupted reinstall may have replaced only part of the environment.
    let ready = runtime.join("ready");
    if ready.exists() {
        fs::remove_file(&ready).map_err(|e| e.to_string())?;
    }
    if reinstall {
        install.arg("--reinstall");
    }
    voices::run(
        &mut install,
        cancel,
        || {},
        "Could not install Piper. Check uv and your connection.",
    )?;
    fs::write(ready, b"1.9.2").map_err(|e| e.to_string())
}

fn detect(text: &str) -> Language {
    let sample: String = text.chars().take(512).collect();
    let mut han = false;
    for c in sample.chars() {
        match c {
            '\u{3040}'..='\u{30ff}' | '\u{ff66}'..='\u{ff9f}' => return Language::Japanese,
            '\u{ac00}'..='\u{d7af}' | '\u{1100}'..='\u{11ff}' | '\u{3130}'..='\u{318f}' => {
                return Language::Korean;
            }
            '\u{3400}'..='\u{9fff}' => han = true,
            _ => {}
        }
    }
    if han {
        return Language::Chinese;
    }
    let lower = sample.to_lowercase();
    if lower.contains(['ä', 'ö', 'ü', 'ß']) {
        return Language::German;
    }
    if lower.contains([
        'à', 'â', 'ç', 'é', 'è', 'ê', 'ë', 'î', 'ï', 'ô', 'ù', 'û', 'œ',
    ]) {
        return Language::French;
    }
    for word in lower.split(|c: char| !c.is_alphabetic()) {
        match word {
            "bonjour" | "merci" | "salut" | "une" | "les" | "des" | "vous" | "je" | "nous"
            | "dans" | "pour" | "avec" => return Language::French,
            "hallo" | "danke" | "guten" | "ich" | "wir" | "ist" | "der" | "das" | "ein"
            | "eine" | "und" | "nicht" => return Language::German,
            _ => {}
        }
    }
    Language::English
}

fn choose(request: &SpeechRequest) -> Result<Voice, SpeechError> {
    let language = request.language.unwrap_or_else(|| detect(&request.text));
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
        let process = Command::new(python(root))
            .args(["-I", "-B", "-u", "-c", WORKER])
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
                        return Err(SpeechError::Configuration(
                            "Check the Piper installation and PortAudio in Speech settings.",
                        ));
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
