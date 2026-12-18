use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    thread,
};

use anyhow::{Context as _, Result, bail};
use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
use async_channel::Sender;
use futures_lite::{StreamExt, future::block_on};

mod kwin;
mod selection;
pub mod tray;

pub use selection::Selection;

use super::{
    APP_ID, AutostartHost, Command, PopupHost, PopupMode,
    shortcut::{GlobalShortcut, GlobalShortcutAction, GlobalShortcutHost},
};

struct LinuxAutostartHost {
    desktop_path: Option<PathBuf>,
    executable: Option<PathBuf>,
}

impl LinuxAutostartHost {
    fn system() -> Self {
        let desktop_path = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
            .map(|config| config.join("autostart").join(format!("{APP_ID}.desktop")));
        let executable = env::var_os("APPIMAGE")
            .map(PathBuf::from)
            .filter(|path| !path.as_os_str().is_empty())
            .or_else(|| env::current_exe().ok());
        Self {
            desktop_path,
            executable,
        }
    }
}

impl AutostartHost for LinuxAutostartHost {
    fn is_enabled(&self) -> bool {
        self.desktop_path.as_deref().is_some_and(Path::is_file)
    }

    fn set_enabled(&self, enabled: bool) -> Result<()> {
        let desktop_path = self
            .desktop_path
            .as_deref()
            .context("Could not determine the XDG autostart directory")?;
        if enabled {
            let executable = self
                .executable
                .as_deref()
                .context("Could not determine the Altumflow executable path")?
                .to_str()
                .context("The Altumflow executable path is not valid UTF-8")?;
            let parent = desktop_path
                .parent()
                .context("Autostart desktop entry path has no parent directory")?;
            fs::create_dir_all(parent)?;
            let escaped = executable
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('$', "\\$")
                .replace('`', "\\`");
            let contents = format!(
                "[Desktop Entry]\nType=Application\nName=Altumflow\nComment=Desktop translation popup\nExec=\"{escaped}\" serve\nIcon={APP_ID}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
            );
            fs::write(desktop_path, contents)?;
        } else {
            match fs::remove_file(desktop_path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }
}

pub fn system_autostart_host() -> Arc<dyn AutostartHost> {
    Arc::new(LinuxAutostartHost::system())
}

struct UnsupportedShortcutHost;

impl GlobalShortcutHost for UnsupportedShortcutHost {
    fn supports_in_app_binding(&self) -> bool {
        false
    }

    fn set_shortcut(
        &self,
        _action: GlobalShortcutAction,
        _shortcut: Option<GlobalShortcut>,
    ) -> Result<()> {
        bail!("In-app global shortcut binding is not supported on this Linux desktop")
    }

    fn set_paused(&self, _paused: bool) {}
}

pub fn system_shortcut_host() -> Arc<dyn GlobalShortcutHost> {
    Arc::new(UnsupportedShortcutHost)
}

pub fn start_shortcuts(
    _sender: Sender<Command>,
    _initial: &[(GlobalShortcutAction, Option<GlobalShortcut>)],
) {
}

pub fn shutdown_shortcuts() {}

pub fn set_dock_visible(_visible: bool) {}

const SHORTCUT_ID: &str = "translate-selection";

pub fn system_popup_host() -> Arc<dyn PopupHost> {
    Arc::new(SystemPopupHost)
}

struct SystemPopupHost;

impl PopupHost for SystemPopupHost {
    fn manages_dismiss_and_pin_on_open(&self) -> bool {
        is_hyprland()
    }

    fn set_mode(&self, mode: PopupMode, auto_dismiss: bool) -> Result<()> {
        set_popup_pinned(mode.is_pinned(), auto_dismiss)
    }
}

pub(super) fn is_hyprland() -> bool {
    env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| {
        desktop
            .split(':')
            .any(|name| name.eq_ignore_ascii_case("Hyprland"))
    }) && env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|id| !id.is_empty())
}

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

fn is_kde() -> bool {
    env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| {
        desktop
            .split(':')
            .any(|name| name.eq_ignore_ascii_case("KDE"))
    })
}

pub(super) fn is_omarchy() -> bool {
    let os_release = fs::read_to_string("/etc/os-release")
        .or_else(|_| fs::read_to_string("/usr/lib/os-release"));
    os_release.is_ok_and(|release| {
        release.lines().any(|line| {
            line.strip_prefix("ID=")
                .is_some_and(|id| id.trim_matches(['"', '\'']) == "omarchy")
        })
    })
}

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
        script.push_str(include_str!("linux/hyprland_popup.lua"));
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

pub fn cleanup_popup() {
    if is_kde() {
        let _ = block_on(kwin::cleanup_popup());
    }
}

fn set_popup_pinned(pinned: bool, auto_dismiss: bool) -> Result<()> {
    if is_hyprland() {
        let script = format!(
            "local policy = altumflow_popup_policy; if not policy or not policy.apply_pin then return false end; policy.auto_dismiss = {auto_dismiss}; policy.pinned = {pinned}; return policy.apply_pin()"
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
    if is_kde() {
        return block_on(kwin::set_popup_pinned(pinned));
    }
    if pinned {
        bail!("This compositor does not support changing the translation popup's stacking order")
    }
    Ok(())
}

pub(super) fn instance_directory() -> Result<PathBuf> {
    let runtime = env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is required")?;
    let display = env::var("WAYLAND_DISPLAY").context("A Wayland session is required")?;
    let display_name = Path::new(&display)
        .file_name()
        .context("Invalid Wayland display")?;
    Ok(PathBuf::from(runtime).join("altumflow").join(display_name))
}

#[derive(Default)]
struct TrayControl {
    commands: Option<Sender<Command>>,
    stop: Option<Sender<()>>,
    changes: Option<Sender<()>>,
    update_available: bool,
}

fn tray_control() -> &'static Mutex<TrayControl> {
    static CONTROL: OnceLock<Mutex<TrayControl>> = OnceLock::new();
    CONTROL.get_or_init(Mutex::default)
}

pub fn start_tray(commands: Sender<Command>, visible: bool, cx: &gpui::App) {
    {
        let mut control = tray_control().lock().unwrap();
        control.commands = Some(commands);
    }
    if visible {
        set_tray_visible(true, cx);
    }
}

pub fn set_update_available(available: bool) {
    let mut control = tray_control().lock().unwrap();
    control.update_available = available;
    if let Some(tx) = &control.changes {
        let _ = tx.try_send(());
    }
}

pub fn set_tray_visible(visible: bool, cx: &gpui::App) {
    let mut control = tray_control().lock().unwrap();
    if visible {
        if control.stop.is_some() {
            return;
        }
        let Some(commands) = control.commands.clone() else {
            return;
        };
        let (stop_tx, stop_rx) = async_channel::bounded(1);
        let (changes, rx) = async_channel::bounded(1);
        control.changes = Some(changes);
        control.stop = Some(stop_tx);
        drop(control);
        cx.background_executor()
            .spawn(async move {
                if let Err(error) = tray::run(commands, stop_rx, rx).await {
                    eprintln!("Could not start the Altumflow tray icon. {error:#}");
                }
            })
            .detach();
    } else {
        control.stop.take();
        control.changes.take();
    }
}

pub fn shutdown_tray() {
    let mut control = tray_control().lock().unwrap();
    control.stop.take();
    control.changes.take();
    control.commands.take();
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
