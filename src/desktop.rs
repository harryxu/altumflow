use std::{
    env, fs,
    io::{self, Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, anyhow, bail};
use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
use async_channel::Sender;
use futures_lite::{StreamExt, future::block_on};
use wl_clipboard_rs::paste::{ClipboardType, MimeType, Seat, get_contents};

pub const APP_ID: &str = "io.github.harryxu.Altumflow";
const SHORTCUT_ID: &str = "translate-selection";
pub const MAX_SOURCE_BYTES: usize = 128 * 1024;
const SELECTION_TIMEOUT: Duration = Duration::from_millis(350);

#[cfg(target_os = "linux")]
pub fn is_hyprland() -> bool {
    env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| {
        desktop
            .split(':')
            .any(|name| name.eq_ignore_ascii_case("Hyprland"))
    }) && env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|id| !id.is_empty())
}

#[cfg(target_os = "linux")]
pub fn focus_popup() -> bool {
    if !is_hyprland() {
        return false;
    }
    let pid = std::process::id();
    let script = format!(
        r#"
for _, window in ipairs(hl.get_windows()) do
    if window.pid == {pid} and window.class == "{APP_ID}" then
        hl.dispatch(hl.dsp.focus({{ window = window }}))
        local active = hl.get_active_window()
        return active ~= nil and active.address == window.address
    end
end
return false
"#
    );
    std::process::Command::new("hyprctl")
        .args(["repl", &script])
        .output()
        .is_ok_and(|output| output.status.success() && output.stdout.trim_ascii() == b"true")
}

#[cfg(not(target_os = "linux"))]
pub fn is_hyprland() -> bool {
    false
}

#[cfg(not(target_os = "linux"))]
pub fn focus_popup() -> bool {
    false
}

#[cfg(target_os = "linux")]
pub fn prepare_popup(auto_dismiss: bool) -> Result<()> {
    if !is_hyprland() {
        return Ok(());
    }

    let os_release = fs::read_to_string("/etc/os-release")
        .or_else(|_| fs::read_to_string("/usr/lib/os-release"));
    let is_omarchy = os_release.is_ok_and(|release| {
        release.lines().any(|line| {
            line.strip_prefix("ID=")
                .is_some_and(|id| id.trim_matches(['"', '\'']) == "omarchy")
        })
    });

    let mut script = String::new();
    if is_omarchy {
        let class = APP_ID.replace('.', "\\.");
        script.push_str(&format!(
            r#"
local class = [[^{class}$]]
local registered = false
for _, pattern in ipairs(o.floating_apps.class) do
    if pattern == class then registered = true; break end
end
if not registered then
    o.window(class, {{ name = "altumflow-runtime-popup", float = true }})
end
"#
        ));
    }
    if auto_dismiss {
        script.push_str(&format!(
            "altumflow_popup_owner = {}\naltumflow_popup_class = {:?}\n{}",
            std::process::id(),
            APP_ID,
            include_str!("hyprland_popup.lua")
        ));
    }
    if script.is_empty() {
        return Ok(());
    }
    // Omarchy recreates its Lua state on reload. Check its registration before
    // opening each popup so the workspace rule keeps excluding Altumflow.
    let output = std::process::Command::new("hyprctl")
        .args(["eval", &script])
        .output()
        .context("Could not run hyprctl")?;
    if !output.status.success() || String::from_utf8_lossy(&output.stdout).trim() != "ok" {
        bail!("Hyprland did not accept the Altumflow popup configuration");
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn prepare_popup(_auto_dismiss: bool) -> Result<()> {
    Ok(())
}

#[derive(Clone, Copy)]
pub enum Command {
    Activate,
    Demo,
    Quit,
}

impl Command {
    fn byte(self) -> u8 {
        match self {
            Self::Activate => b'a',
            Self::Demo => b'd',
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
                        b'a' => Command::Activate,
                        b'd' => Command::Demo,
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
                "Global shortcut unavailable. Bind `altumflow translate` in your desktop settings. {error}"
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
        if signal.shortcut_id() == SHORTCUT_ID && sender.send(Command::Activate).await.is_err() {
            break;
        }
    }
    Ok(())
}

pub fn read_selection() -> Result<Option<String>> {
    use wl_clipboard_rs::paste::Error::{ClipboardEmpty, NoMimeType, NoSeats};

    let (mut pipe, _) =
        match get_contents(ClipboardType::Primary, Seat::Unspecified, MimeType::Text) {
            Ok(contents) => contents,
            Err(ClipboardEmpty | NoMimeType | NoSeats) => return Ok(None),
            Err(error) => return Err(anyhow!(error)),
        };

    let mut bytes = Vec::new();
    let deadline = Instant::now() + SELECTION_TIMEOUT;
    let mut buffer = [0; 8192];
    loop {
        use rustix::event::{PollFd, PollFlags, Timespec, poll};

        let remaining = deadline.saturating_duration_since(Instant::now());
        let timeout = Timespec::try_from(remaining)?;
        let mut descriptor = [PollFd::new(&pipe, PollFlags::IN)];
        match poll(&mut descriptor, Some(&timeout)) {
            Ok(0) => bail!("The selection did not respond. Copy the text and paste it here."),
            Err(rustix::io::Errno::INTR) => continue,
            Err(error) => return Err(error.into()),
            Ok(_) => {}
        }
        let count = pipe.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        if bytes.len() + count > MAX_SOURCE_BYTES {
            bail!("The selection is too long. Select a shorter passage.");
        }
        bytes.extend_from_slice(&buffer[..count]);
    }
    let source = String::from_utf8(bytes).context("The selection is not valid UTF-8 text")?;
    Ok((!source.trim().is_empty()).then_some(source))
}
