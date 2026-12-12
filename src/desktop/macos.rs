use std::{path::PathBuf, sync::Arc};

use anyhow::{Result, bail};
use async_channel::Sender;

use super::{Command, PopupHost};

#[derive(Default)]
pub struct Selection;

impl Selection {
    pub fn capture(&mut self) -> Result<Option<String>> {
        bail!("Selection capture is not implemented on macOS yet.")
    }
}

pub mod tray;

pub fn system_popup_host() -> Arc<dyn PopupHost> {
    Arc::new(SystemPopupHost)
}

struct SystemPopupHost;

impl PopupHost for SystemPopupHost {
    fn manages_dismiss_and_pin_on_open(&self) -> bool {
        false
    }

    fn set_pinned(&self, _pinned: bool, _auto_dismiss: bool) -> Result<()> {
        bail!("Pinning the translation popup is not implemented on macOS yet.")
    }
}

pub fn focus_popup() -> bool {
    false
}

pub fn prepare_popup(_auto_dismiss: bool, _pinned: bool) -> Result<()> {
    Ok(())
}

pub fn cleanup_popup() {}

pub(super) fn instance_directory() -> Result<PathBuf> {
    Ok(std::env::temp_dir().join("altumflow"))
}

pub fn start_tray(commands: Sender<Command>, _cx: &gpui::App) {
    if let Err(error) = tray::start(commands) {
        eprintln!("Could not start the Altumflow tray icon. {error:#}");
    }
}

pub fn shutdown_tray() {
    tray::shutdown();
}

pub fn register_shortcut(_sender: Sender<Command>) {}
