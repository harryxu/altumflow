use std::collections::HashSet;

use gpui::{App, Global, Window, WindowId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupMode {
    Popup,
    Window,
    AlwaysOnTop,
}

impl PopupMode {
    pub fn is_pinned(self) -> bool {
        self == Self::AlwaysOnTop
    }

    pub fn auto_dismiss(self, enabled: bool) -> bool {
        enabled && self == Self::Popup
    }
}

// macOS activation policy belongs to the app, not to individual windows.
#[derive(Default)]
struct DockWindows(HashSet<WindowId>);

impl Global for DockWindows {}

impl DockWindows {
    fn set(&mut self, id: WindowId, visible: bool) {
        let was_visible = !self.0.is_empty();
        if visible {
            self.0.insert(id);
        } else {
            self.0.remove(&id);
        }
        let is_visible = !self.0.is_empty();
        if was_visible != is_visible && !cfg!(test) {
            super::platform::set_dock_visible(is_visible);
        }
    }
}

pub fn set_window_in_dock(window: &Window, visible: bool, cx: &mut App) {
    if !cx.has_global::<DockWindows>() {
        cx.set_global(DockWindows::default());
        cx.on_window_closed(|cx, id| {
            cx.global_mut::<DockWindows>().set(id, false);
        })
        .detach();
    }
    cx.global_mut::<DockWindows>()
        .set(window.window_handle().window_id(), visible);
}

#[cfg(test)]
pub(crate) fn dock_visible(cx: &App) -> bool {
    !cx.global::<DockWindows>().0.is_empty()
}
