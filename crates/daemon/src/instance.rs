use std::{
    env, fs,
    io::{self, Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use anyhow::{Context as _, Result};
use ashpd::{
    desktop::global_shortcuts::{GlobalShortcuts, NewShortcut},
    zbus::connection::Builder,
};
use async_channel::Sender;
use futures_lite::{StreamExt, future::block_on};

const SHORTCUT_ID: &str = "translate-selection";
const KWIN_BUS: &str = "org.kde.KWin";
const KWIN_SCRIPTING_PATH: &str = "/Scripting";
const KWIN_SCRIPTING_INTERFACE: &str = "org.kde.kwin.Scripting";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Translate,
    TranslateSelection,
    OpenSettings,
    Quit,
}

impl Command {
    fn byte(self) -> u8 {
        match self {
            Self::Translate => b't',
            Self::TranslateSelection => b'a',
            Self::OpenSettings => b's',
            Self::Quit => b'q',
        }
    }
}

pub struct Instance {
    listener: UnixListener,
    directory: PathBuf,
    socket_path: PathBuf,
    _lock: fs::File,
}

impl Instance {
    pub fn acquire(command: Option<Command>) -> Result<Option<Self>> {
        let runtime = env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is required")?;
        let display = env::var("WAYLAND_DISPLAY").context("A Wayland session is required")?;
        let display_name = Path::new(&display)
            .file_name()
            .context("Invalid Wayland display")?;
        let directory = PathBuf::from(runtime).join("altumflow").join(display_name);
        fs::create_dir_all(&directory)?;
        let socket_path = directory.join("command");
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join("lock"))?;

        if let Err(error) = lock.try_lock() {
            return match error {
                std::fs::TryLockError::WouldBlock => {
                    if let Some(command) = command {
                        forward(&socket_path, command)?;
                    }
                    Ok(None)
                }
                std::fs::TryLockError::Error(error) => Err(error.into()),
            };
        }

        if matches!(command, Some(Command::Quit)) {
            return Ok(None);
        }
        match fs::remove_file(&socket_path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let listener =
            UnixListener::bind(&socket_path).context("Could not bind activation socket")?;
        Ok(Some(Self {
            listener,
            directory,
            socket_path,
            _lock: lock,
        }))
    }

    pub fn runtime_dir(&self) -> &Path {
        &self.directory
    }

    pub fn listen(&self, sender: Sender<Command>) -> Result<()> {
        let listener = self.listener.try_clone()?;
        thread::Builder::new()
            .name("altumflow-activation".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { continue };
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
                    let mut byte = [0];
                    if stream.read_exact(&mut byte).is_err() {
                        continue;
                    }
                    let command = match byte[0] {
                        b't' => Command::Translate,
                        b'a' => Command::TranslateSelection,
                        b's' => Command::OpenSettings,
                        b'q' => Command::Quit,
                        _ => continue,
                    };
                    if sender.send_blocking(command).is_err() {
                        break;
                    }
                }
            })?;
        Ok(())
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.socket_path);
    }
}

fn forward(socket_path: &Path, command: Command) -> Result<()> {
    // The instance takes the lock before binding its socket.
    for attempt in 0..20 {
        match UnixStream::connect(socket_path) {
            Ok(mut stream) => return Ok(stream.write_all(&[command.byte()])?),
            Err(error)
                if attempt < 19
                    && matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                    ) =>
            {
                thread::sleep(Duration::from_millis(10));
            }
            Err(error) => return Err(error).context("Could not reach the running instance"),
        }
    }
    unreachable!()
}

pub fn register_shortcut(sender: Sender<Command>) {
    thread::spawn(move || {
        if let Err(error) = block_on(listen_for_shortcut(sender)) {
            eprintln!(
                "Global shortcut unavailable. Bind `altumflow translate -s` in your desktop settings. {error}"
            );
        }
    });
}

async fn listen_for_shortcut(sender: Sender<Command>) -> Result<()> {
    let proxy = GlobalShortcuts::new().await?;
    let session = proxy.create_session(Default::default()).await?;
    let mut activated = proxy.receive_activated().await?;
    proxy
        .bind_shortcuts(
            &session,
            &[NewShortcut::new(SHORTCUT_ID, "Translate selection")],
            None,
            Default::default(),
        )
        .await?
        .response()?;
    while let Some(signal) = activated.next().await {
        if signal.shortcut_id() == SHORTCUT_ID
            && sender.send(Command::TranslateSelection).await.is_err()
        {
            break;
        }
    }
    Ok(())
}

pub fn is_hyprland() -> bool {
    env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| {
        desktop
            .split(':')
            .any(|name| name.eq_ignore_ascii_case("Hyprland"))
    }) && env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|id| !id.is_empty())
}

pub fn is_kde() -> bool {
    env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| {
        desktop
            .split(':')
            .any(|name| name.eq_ignore_ascii_case("KDE"))
    })
}

pub fn is_omarchy() -> bool {
    let os_release = fs::read_to_string("/etc/os-release")
        .or_else(|_| fs::read_to_string("/usr/lib/os-release"));
    os_release.is_ok_and(|release| {
        release.lines().any(|line| {
            line.strip_prefix("ID=")
                .is_some_and(|id| id.trim_matches(['"', '\'']) == "omarchy")
        })
    })
}

pub fn cleanup_popup(session_owner_pid: u32) {
    if is_kde() {
        let _ = block_on(cleanup_kwin_popup(session_owner_pid));
    }
}

async fn cleanup_kwin_popup(session_owner_pid: u32) -> Result<()> {
    let connection = Builder::session()?
        .method_timeout(Duration::from_secs(2))
        .build()
        .await?;
    let plugin_name = format!("altumflow-popup-{session_owner_pid}");
    let _ = connection
        .call_method(
            Some(KWIN_BUS),
            KWIN_SCRIPTING_PATH,
            Some(KWIN_SCRIPTING_INTERFACE),
            "unloadScript",
            &(plugin_name.as_str(),),
        )
        .await;
    Ok(())
}
