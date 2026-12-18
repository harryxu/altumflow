use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
};

use anyhow::Result;
use async_channel::Sender;

use super::{
    AutostartHost, Command, PopupHost, PopupMode,
    shortcut::{GlobalShortcut, GlobalShortcutAction, GlobalShortcutHost},
};

mod autostart;
mod selection;
pub mod shortcut;
pub mod tray;
mod window;

pub use selection::Selection;
pub use tray::set_update_available;

pub fn system_autostart_host() -> Arc<dyn AutostartHost> {
    autostart::system_autostart_host()
}

fn shared_shortcut_host() -> &'static Arc<shortcut::MacosShortcutHost> {
    static HOST: OnceLock<Arc<shortcut::MacosShortcutHost>> = OnceLock::new();
    HOST.get_or_init(shortcut::MacosShortcutHost::new)
}

pub fn system_shortcut_host() -> Arc<dyn GlobalShortcutHost> {
    shared_shortcut_host().clone()
}

pub fn start_shortcuts(
    sender: Sender<Command>,
    initial: &[(GlobalShortcutAction, Option<GlobalShortcut>)],
) {
    if let Err(error) = shared_shortcut_host().install(sender, initial) {
        eprintln!("Could not register the macOS global shortcuts. {error:#}");
    }
}

pub fn shutdown_shortcuts() {
    shared_shortcut_host().shutdown();
}

pub fn system_popup_host() -> Arc<dyn PopupHost> {
    Arc::new(SystemPopupHost)
}

struct SystemPopupHost;

impl PopupHost for SystemPopupHost {
    fn popup_still_focused(&self) -> bool {
        window::focused_popup().is_some()
    }

    fn manages_dismiss_and_pin_on_open(&self) -> bool {
        false
    }

    fn set_mode(&self, mode: PopupMode, _auto_dismiss: bool) -> Result<()> {
        window::set_popup_mode(mode)
    }
}

pub fn focus_popup() -> bool {
    window::focus_popup()
}

pub fn active_display_id() -> Option<gpui::DisplayId> {
    window::active_display_id()
}

pub fn set_dock_visible(visible: bool) {
    window::set_dock_visible(visible);
}

pub fn prepare_popup(_auto_dismiss: bool, _pinned: bool) -> Result<()> {
    Ok(())
}

pub fn cleanup_popup() {}

pub(super) fn instance_directory() -> Result<PathBuf> {
    Ok(std::env::temp_dir().join("altumflow"))
}

pub fn start_tray(commands: Sender<Command>, visible: bool, _cx: &gpui::App) {
    if let Err(error) = tray::start(commands, visible) {
        eprintln!("Could not start the Altumflow tray icon. {error:#}");
    }
}

pub fn set_tray_visible(visible: bool, _cx: &gpui::App) {
    if let Err(error) = tray::set_visible(visible) {
        eprintln!("Could not update the Altumflow tray icon visibility. {error:#}");
    }
}

pub fn shutdown_tray() {
    tray::shutdown();
}

pub fn register_shortcut(_sender: Sender<Command>) {}
