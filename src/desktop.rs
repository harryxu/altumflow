use std::{
    env, fs,
    io::{self, Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::Duration,
};

use anyhow::{Context as _, Result, bail};
use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
use async_channel::Sender;
use futures_lite::{StreamExt, future::block_on};
mod kwin;
mod selection;
pub mod tray;

pub use selection::Selection;

pub const APP_ID: &str = "io.github.harryxu.Altumflow";
const SHORTCUT_ID: &str = "translate-selection";

/// Desktop compositor seam used by the translation popup.
pub trait PopupHost: Send + Sync {
    /// Returns `true` when the desktop compositor manages auto-dismiss and
    /// initial pin restoration out-of-process.
    fn manages_dismiss_and_pin_on_open(&self) -> bool;

    /// Applies the popup's always-on-top pin state in the desktop compositor.
    /// Call from a background executor because this may perform blocking IPC.
    fn set_pinned(&self, pinned: bool, auto_dismiss: bool) -> Result<()>;
}

pub fn system_popup_host() -> Arc<dyn PopupHost> {
    Arc::new(SystemPopupHost)
}

struct SystemPopupHost;

impl PopupHost for SystemPopupHost {
    fn manages_dismiss_and_pin_on_open(&self) -> bool {
        is_hyprland()
    }

    fn set_pinned(&self, pinned: bool, auto_dismiss: bool) -> Result<()> {
        set_popup_pinned(pinned, auto_dismiss)
    }
}

#[cfg(target_os = "linux")]
fn is_hyprland() -> bool {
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
fn is_hyprland() -> bool {
    false
}

#[cfg(not(target_os = "linux"))]
pub fn focus_popup() -> bool {
    false
}

#[cfg(target_os = "linux")]
fn is_kde() -> bool {
    env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| {
        desktop
            .split(':')
            .any(|name| name.eq_ignore_ascii_case("KDE"))
    })
}

#[cfg(target_os = "linux")]
fn is_omarchy() -> bool {
    let os_release = fs::read_to_string("/etc/os-release")
        .or_else(|_| fs::read_to_string("/usr/lib/os-release"));
    os_release.is_ok_and(|release| {
        release.lines().any(|line| {
            line.strip_prefix("ID=")
                .is_some_and(|id| id.trim_matches(['"', '\'']) == "omarchy")
        })
    })
}

#[cfg(not(target_os = "linux"))]
fn is_omarchy() -> bool {
    false
}

#[cfg(target_os = "linux")]
pub fn prepare_popup(auto_dismiss: bool, pinned: bool) -> Result<()> {
    if is_hyprland() {
        let mut script = String::new();
        if is_omarchy() {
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
local frame = {{
    name = "altumflow-runtime-popup-frame",
    match = {{ class = class }},
    border_size = 0,
    no_shadow = false,
}}
if hl.plugin.hyprbars then
    frame["hyprbars:no_bar"] = true
end
hl.window_rule(frame)
"#
            ));
        }
        let pid = std::process::id();
        script.push_str(&format!(
            "altumflow_popup_policy = altumflow_popup_policy or {{}}\n\
             if altumflow_popup_policy.owner ~= {pid} then\n\
                 altumflow_popup_policy.last_position = nil\n\
             end\n\
             altumflow_popup_policy.owner = {pid}\n\
             altumflow_popup_policy.class = {APP_ID:?}\n\
             altumflow_popup_policy.auto_dismiss = {auto_dismiss}\n\
             altumflow_popup_policy.pinned = {pinned}\n"
        ));
        script.push_str(include_str!("hyprland_popup.lua"));
        // Restore the runtime rules before each open in case Omarchy reloaded.
        let output = std::process::Command::new("hyprctl")
            .args(["eval", &script])
            .output()
            .context("Could not run hyprctl")?;
        if !output.status.success() || String::from_utf8_lossy(&output.stdout).trim() != "ok" {
            bail!(
                "Hyprland did not accept the Altumflow popup configuration: {}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
        }
        return Ok(());
    }
    if is_kde() {
        return block_on(kwin::prepare_popup());
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn prepare_popup(_auto_dismiss: bool, _pinned: bool) -> Result<()> {
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn cleanup_popup() {
    if is_kde() {
        let _ = block_on(kwin::cleanup_popup());
    }
}

#[cfg(not(target_os = "linux"))]
pub fn cleanup_popup() {}

fn set_popup_pinned(pinned: bool, auto_dismiss: bool) -> Result<()> {
    #[cfg(target_os = "linux")]
    if is_hyprland() {
        let script = format!(
            "local policy = altumflow_popup_policy; if not policy or not policy.apply_pin then return false end; policy.pinned = {pinned}; return policy.apply_pin()"
        );
        let apply = || -> Result<bool> {
            let output = std::process::Command::new("hyprctl")
                .args(["repl", &script])
                .output()
                .context("Could not run hyprctl")?;
            Ok(output.status.success() && output.stdout.trim_ascii() == b"true")
        };
        if !apply()? {
            // A compositor configuration reload may have removed the popup policy.
            prepare_popup(auto_dismiss, pinned)?;
            if !apply()? {
                bail!("Hyprland did not change the translation popup pin");
            }
        }
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    if is_kde() {
        return block_on(kwin::set_popup_pinned(pinned));
    }
    bail!("This compositor does not support changing the translation popup's stacking order")
}

#[derive(Clone, Copy)]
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
