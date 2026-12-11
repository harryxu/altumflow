use std::{
    env, fs,
    io::{self, BufReader, BufWriter},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    process::{Child, Command as ProcessCommand, Stdio},
    thread,
    time::{Duration, Instant},
};

use altumflow_ipc::{DaemonToUi, SessionState, UiToDaemon, read_message, write_message};
use anyhow::{Context as _, Result, bail};
use async_channel::Sender;

const WORKER_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const WORKER_QUIT_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub enum WorkerEvent {
    Message {
        worker_id: u64,
        message: UiToDaemon,
    },
    Exited {
        worker_id: u64,
    },
}

struct ActiveWorker {
    id: u64,
    child: Child,
    writer: BufWriter<UnixStream>,
    last_sent_seq: u64,
}

impl ActiveWorker {
    fn reap_async(mut self) {
        drop(self.writer);
        thread::Builder::new()
            .name("altumflow-ui-reaper".into())
            .spawn(move || {
                let deadline = Instant::now() + WORKER_QUIT_TIMEOUT;
                loop {
                    match self.child.try_wait() {
                        Ok(Some(_)) | Err(_) => return,
                        Ok(None) if Instant::now() >= deadline => {
                            let _ = self.child.kill();
                            let _ = self.child.wait();
                            return;
                        }
                        Ok(None) => thread::sleep(Duration::from_millis(25)),
                    }
                }
            })
            .ok();
    }

    fn shutdown_blocking(mut self) {
        let _ = write_message(&mut self.writer, &DaemonToUi::Quit);
        drop(self.writer);
        let deadline = Instant::now() + WORKER_QUIT_TIMEOUT;
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) | Err(_) => return,
                Ok(None) if Instant::now() >= deadline => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    return;
                }
                Ok(None) => thread::sleep(Duration::from_millis(25)),
            }
        }
    }
}

pub struct WorkerManager {
    runtime_dir: PathBuf,
    ui_binary: PathBuf,
    session_owner_pid: u32,
    auto_dismiss: bool,
    idle_timeout_secs: u64,
    session: SessionState,
    event_tx: Sender<WorkerEvent>,
    active: Option<ActiveWorker>,
    next_worker_id: u64,
    next_seq: u64,
}

impl WorkerManager {
    pub fn new(
        runtime_dir: PathBuf,
        auto_dismiss: bool,
        idle_timeout_secs: u64,
        event_tx: Sender<WorkerEvent>,
    ) -> Self {
        Self::with_binary(
            runtime_dir,
            resolve_ui_binary(),
            std::process::id(),
            auto_dismiss,
            idle_timeout_secs,
            event_tx,
        )
    }

    pub fn with_binary(
        runtime_dir: PathBuf,
        ui_binary: PathBuf,
        session_owner_pid: u32,
        auto_dismiss: bool,
        idle_timeout_secs: u64,
        event_tx: Sender<WorkerEvent>,
    ) -> Self {
        Self {
            runtime_dir,
            ui_binary,
            session_owner_pid,
            auto_dismiss,
            idle_timeout_secs,
            session: SessionState::default(),
            event_tx,
            active: None,
            next_worker_id: 1,
            next_seq: 1,
        }
    }

    pub fn send_command(&mut self, make_message: impl FnOnce(u64) -> DaemonToUi) -> Result<()> {
        let seq = self.next_seq;
        self.next_seq += 1;
        let message = make_message(seq);

        if let Some(worker) = self.active.as_mut() {
            if write_message(&mut worker.writer, &message).is_ok() {
                worker.last_sent_seq = seq;
                return Ok(());
            }
            if let Some(dead) = self.active.take() {
                dead.reap_async();
            }
        }

        let mut worker = self.spawn_worker()?;
        write_message(&mut worker.writer, &message).context("Could not send command to UI worker")?;
        worker.last_sent_seq = seq;
        self.active = Some(worker);
        Ok(())
    }

    pub fn handle_event(&mut self, event: WorkerEvent) {
        match event {
            WorkerEvent::Message { worker_id, message } => {
                if self.active.as_ref().is_none_or(|w| w.id != worker_id) {
                    return;
                }
                match message {
                    UiToDaemon::Ready => {}
                    UiToDaemon::SessionUpdated(session) => {
                        self.session = session;
                    }
                    UiToDaemon::IdleShutdownRequest { last_seq } => {
                        if let Some(worker) = self.active.as_ref()
                            && worker.last_sent_seq == last_seq
                        {
                            let mut worker = self.active.take().expect("checked above");
                            let _ = write_message(&mut worker.writer, &DaemonToUi::Quit);
                            worker.reap_async();
                        }
                    }
                }
            }
            WorkerEvent::Exited { worker_id } => {
                if self.active.as_ref().is_some_and(|w| w.id == worker_id)
                    && let Some(worker) = self.active.take()
                {
                    worker.reap_async();
                }
            }
        }
    }

    pub fn shutdown(&mut self) {
        if let Some(worker) = self.active.take() {
            worker.shutdown_blocking();
        }
    }

    #[cfg(test)]
    pub fn has_active_worker(&self) -> bool {
        self.active.is_some()
    }

    #[cfg(test)]
    pub fn session(&self) -> &SessionState {
        &self.session
    }

    fn spawn_worker(&mut self) -> Result<ActiveWorker> {
        let worker_id = self.next_worker_id;
        self.next_worker_id += 1;
        let socket_path = self
            .runtime_dir
            .join(format!("ui-{}-{worker_id}.sock", self.session_owner_pid));
        let _ = fs::remove_file(&socket_path);
        let listener = UnixListener::bind(&socket_path).with_context(|| {
            format!("Could not bind UI worker socket {}", socket_path.display())
        })?;
        listener.set_nonblocking(true)?;

        let mut child = ProcessCommand::new(&self.ui_binary)
            .arg("--socket")
            .arg(&socket_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .with_context(|| {
                let _ = fs::remove_file(&socket_path);
                format!(
                    "Could not start Altumflow UI worker ({})",
                    self.ui_binary.display()
                )
            })?;

        let stream = match accept_with_timeout(&listener, &mut child, WORKER_CONNECT_TIMEOUT) {
            Ok(stream) => {
                let _ = fs::remove_file(&socket_path);
                stream
            }
            Err(error) => {
                let _ = fs::remove_file(&socket_path);
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        };

        stream.set_nonblocking(false)?;
        let reader_stream = stream.try_clone()?;
        let event_tx = self.event_tx.clone();
        thread::Builder::new()
            .name(format!("altumflow-ui-reader-{worker_id}"))
            .spawn(move || {
                let mut reader = BufReader::new(reader_stream);
                loop {
                    match read_message::<UiToDaemon>(&mut reader) {
                        Ok(Some(message)) => {
                            if event_tx
                                .send_blocking(WorkerEvent::Message { worker_id, message })
                                .is_err()
                            {
                                break;
                            }
                        }
                        Ok(None) | Err(_) => break,
                    }
                }
                let _ = event_tx.send_blocking(WorkerEvent::Exited { worker_id });
            })?;

        let mut writer = BufWriter::new(stream);
        write_message(
            &mut writer,
            &DaemonToUi::Init {
                session_owner_pid: self.session_owner_pid,
                auto_dismiss: self.auto_dismiss,
                idle_timeout_secs: self.idle_timeout_secs,
                session: self.session.clone(),
            },
        )
        .context("Could not initialize UI worker")?;

        Ok(ActiveWorker {
            id: worker_id,
            child,
            writer,
            last_sent_seq: 0,
        })
    }
}

fn accept_with_timeout(
    listener: &UnixListener,
    child: &mut Child,
    timeout: Duration,
) -> Result<UnixStream> {
    let deadline = Instant::now() + timeout;
    loop {
        match listener.accept() {
            Ok((stream, _)) => return Ok(stream),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                if let Some(status) = child.try_wait()? {
                    bail!("Altumflow UI worker exited with {status} before connecting");
                }
                if Instant::now() >= deadline {
                    bail!("Timed out waiting for Altumflow UI worker to connect");
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(error) => return Err(error.into()),
        }
    }
}

fn resolve_ui_binary() -> PathBuf {
    if let Some(path) = env::var_os("ALTUMFLOW_UI_BIN").filter(|value| !value.is_empty()) {
        return PathBuf::from(path);
    }
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join("altumflow-ui");
        if sibling.is_file() {
            return sibling;
        }
    }
    PathBuf::from("altumflow-ui")
}

#[cfg(test)]
mod tests {
    use std::{os::unix::fs::PermissionsExt as _, path::Path, time::SystemTime};

    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = env::temp_dir().join(format!("altumflow-worker-test-{name}-{unique}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_mock_worker(dir: &Path, script: &str) -> PathBuf {
        let path = dir.join("mock-ui.py");
        fs::write(&path, script).unwrap();
        let mut perms = fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&path, perms).unwrap();
        path
    }

    #[test]
    fn persists_session_across_idle_shutdown_and_respawn() {
        let dir = temp_dir("idle-respawn");
        let log = dir.join("worker.log");
        let mock = write_mock_worker(
            &dir,
            &format!(
                r#"#!/usr/bin/env python3
import json, socket, sys

sock_path = sys.argv[2]
s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
s.connect(sock_path)
f = s.makefile("rwb", buffering=0)

def send(obj):
    f.write((json.dumps(obj) + "\n").encode())

send({{"type": "ready"}})
for line in f:
    msg = json.loads(line.decode())
    with open({log_path:?}, "a") as lf:
        lf.write(json.dumps(msg) + "\n")
    t = msg["type"]
    if t == "translate":
        if msg["seq"] == 1:
            send({{"type": "session_updated", "width": 640.0, "height": 560.0, "source_language": "English", "target_language": "Japanese"}})
            send({{"type": "idle_shutdown_request", "last_seq": msg["seq"]}})
    elif t == "quit":
        break
"#,
                log_path = log.to_str().unwrap()
            ),
        );

        let (tx, rx) = async_channel::bounded(16);
        let mut manager = WorkerManager::with_binary(dir.clone(), mock, 777, true, 0, tx);

        manager
            .send_command(|seq| DaemonToUi::Translate {
                seq,
                source: Ok(Some("hello".into())),
                elapsed_ms: 1,
            })
            .unwrap();
        assert!(manager.has_active_worker());

        // Drain Ready, SessionUpdated, IdleShutdownRequest -> manager should shut down worker
        let deadline = Instant::now() + Duration::from_secs(3);
        while manager.has_active_worker() && Instant::now() < deadline {
            if let Ok(event) = rx.recv_blocking() {
                manager.handle_event(event);
            }
        }
        assert!(!manager.has_active_worker());
        assert_eq!(manager.session().width, 640.0);
        assert_eq!(manager.session().height, 560.0);
        assert_eq!(manager.session().source_language.as_deref(), Some("English"));
        assert_eq!(manager.session().target_language, "Japanese");

        // Second command should respawn a fresh worker with the updated session state.
        manager
            .send_command(|seq| DaemonToUi::Translate {
                seq,
                source: Ok(None),
                elapsed_ms: 2,
            })
            .unwrap();
        assert!(manager.has_active_worker());
        manager.shutdown();
        assert!(!manager.has_active_worker());

        let entries: Vec<serde_json::Value> = fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let inits: Vec<_> = entries.iter().filter(|v| v["type"] == "init").collect();
        assert_eq!(inits.len(), 2);
        assert_eq!(inits[0]["session_owner_pid"], 777);
        assert_eq!(inits[0]["session"]["width"], 520.0);
        assert_eq!(inits[1]["session"]["width"], 640.0);
        assert_eq!(inits[1]["session"]["target_language"], "Japanese");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ignores_stale_idle_shutdown_when_newer_command_is_in_flight() {
        let dir = temp_dir("stale-idle");
        let mock = write_mock_worker(
            &dir,
            r#"#!/usr/bin/env python3
import json, socket, sys

sock_path = sys.argv[2]
s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
s.connect(sock_path)
f = s.makefile("rwb", buffering=0)

for line in f:
    msg = json.loads(line.decode())
    if msg["type"] == "quit":
        break
"#,
        );

        let (tx, _rx) = async_channel::bounded(16);
        let mut manager = WorkerManager::with_binary(dir.clone(), mock, 888, true, 0, tx);

        manager
            .send_command(|seq| DaemonToUi::Translate {
                seq,
                source: Ok(None),
                elapsed_ms: 0,
            })
            .unwrap();
        manager
            .send_command(|seq| DaemonToUi::Translate {
                seq,
                source: Ok(Some("second".into())),
                elapsed_ms: 0,
            })
            .unwrap();

        // Simulate a stale IdleShutdownRequest for seq=1 while seq=2 is already in flight.
        manager.handle_event(WorkerEvent::Message {
            worker_id: 1,
            message: UiToDaemon::IdleShutdownRequest { last_seq: 1 },
        });
        assert!(manager.has_active_worker());

        manager.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }
}
