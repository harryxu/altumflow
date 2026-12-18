use std::{
    fs,
    io::{self, Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use anyhow::{Context as _, Result};
use async_channel::Sender;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
pub mod shortcut;
pub(crate) mod window_mode;
pub use window_mode::{PopupMode, set_window_in_dock};

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;

#[cfg(target_os = "macos")]
pub use platform::active_display_id;
pub use platform::{
    Selection, cleanup_popup, focus_popup, prepare_popup, register_shortcut, set_tray_visible,
    set_update_available, shutdown_shortcuts, shutdown_tray, start_shortcuts, start_tray,
    system_autostart_host, system_popup_host, system_shortcut_host,
};

pub const APP_ID: &str = "io.github.harryxu.Altumflow";

pub fn open_directory(directory: &Path) -> io::Result<bool> {
    fs::create_dir_all(directory)?;
    Ok(open_directory_command(directory).status()?.success())
}

pub fn open_directory_command(directory: &Path) -> std::process::Command {
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(not(target_os = "macos"))]
    let program = "xdg-open";

    let mut command = std::process::Command::new(program);
    command.arg(directory);
    command
}

/// Desktop compositor seam used by the translation popup.
pub trait PopupHost: Send + Sync {
    /// Returns `true` when the desktop compositor manages auto-dismiss and
    /// initial pin restoration out-of-process.
    fn manages_dismiss_and_pin_on_open(&self) -> bool;

    /// A queued focus-loss notification may already be stale on some desktops.
    fn popup_still_focused(&self) -> bool {
        false
    }

    /// Applies the window mode and focus-loss policy in the desktop compositor.
    /// Call from a background executor because this may perform blocking IPC.
    fn set_mode(&self, mode: PopupMode, auto_dismiss: bool) -> Result<()>;
}

/// Platform-independent seam for managing launch-at-login registration.
pub trait AutostartHost: Send + Sync {
    /// Returns `true` when launch-at-login is currently enabled in the OS.
    fn is_enabled(&self) -> bool;

    /// Enables or disables launch-at-login in the OS.
    fn set_enabled(&self, enabled: bool) -> Result<()>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Translate,
    TranslateSelection,
    OpenSettings,
    OpenAbout,
    CheckUpdates,
    Quit,
}

impl Command {
    fn byte(self) -> u8 {
        match self {
            Self::Translate => b't',
            Self::TranslateSelection => b'a',
            Self::OpenSettings => b's',
            Self::OpenAbout => b'b',
            Self::CheckUpdates => b'u',
            Self::Quit => b'q',
        }
    }
}

pub struct Instance {
    listener: UnixListener,
    socket_path: PathBuf,
    _lock: fs::File,
}

impl Instance {
    pub fn acquire(command: Option<Command>) -> Result<Option<Self>> {
        let directory = platform::instance_directory()?;
        Self::acquire_in(&directory, command)
    }

    pub fn acquire_in(directory: &Path, command: Option<Command>) -> Result<Option<Self>> {
        fs::create_dir_all(directory)?;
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
            socket_path,
            _lock: lock,
        }))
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
                        b'b' => Command::OpenAbout,
                        b'u' => Command::CheckUpdates,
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

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use super::*;

    fn unique_test_dir(prefix: &str) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("altumflow-{prefix}-{}-{unique}", std::process::id()))
    }

    #[test]
    fn instance_forwards_commands_and_cleans_up_socket() {
        let dir = unique_test_dir("instance");
        let (sender, receiver) = async_channel::bounded(8);

        let primary = Instance::acquire_in(&dir, None)
            .unwrap()
            .expect("first instance should acquire lock");
        primary.listen(sender).unwrap();

        for expected in [
            Command::Translate,
            Command::TranslateSelection,
            Command::OpenSettings,
            Command::OpenAbout,
            Command::CheckUpdates,
            Command::Quit,
        ] {
            assert!(Instance::acquire_in(&dir, Some(expected)).unwrap().is_none());
            assert_eq!(receiver.recv_blocking().unwrap(), expected);
        }

        let socket_path = dir.join("command");
        assert!(socket_path.exists());
        drop(primary);
        assert!(!socket_path.exists());

        assert!(
            Instance::acquire_in(&dir, Some(Command::Quit))
                .unwrap()
                .is_none()
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_instance_directory_uses_temp_dir() {
        let dir = platform::instance_directory().unwrap();
        assert_eq!(dir, std::env::temp_dir().join("altumflow"));
    }

    #[test]
    fn open_directory_command_uses_platform_opener() {
        let dir = Path::new("/tmp/altumflow-config");
        let command = open_directory_command(dir);
        #[cfg(target_os = "macos")]
        assert_eq!(command.get_program(), "open");
        #[cfg(target_os = "linux")]
        assert_eq!(command.get_program(), "xdg-open");
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args, vec![dir.as_os_str()]);
    }
}
