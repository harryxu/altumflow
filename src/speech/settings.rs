//! GPUI contracts for selecting and configuring one speech provider at a time.

use std::rc::Rc;

use gpui_kit::{AnyView, App, Window};

use super::{SpeechError, SpeechProvider, SpeechProviderId, SpeechSession};

/// Call after applying a change that invalidates an open session.
pub type SpeechSettingsChanged = Rc<dyn Fn(&mut App)>;

pub trait SpeechSettings {
    /// Include providers whose prerequisites are still missing.
    fn providers(&self) -> Vec<SpeechProvider>;

    /// None clears the selection. Keep each provider's own settings across switches.
    fn select(&mut self, id: Option<SpeechProviderId>, cx: &mut App);

    /// None for no selection or an unknown saved ID. Never choose a fallback.
    fn selected(&self) -> Option<&dyn SpeechProviderSettings>;
}

pub trait SpeechProviderSettings {
    fn provider(&self) -> SpeechProvider;

    /// Create a window-scoped view. The provider owns its controls, validation,
    /// downloads and credentials. Keep configuration available after the view closes.
    fn open_panel(
        &self,
        changed: SpeechSettingsChanged,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyView;

    /// Check prerequisites on first use. Transfer a fresh backend to the popup
    /// without blocking the UI or keeping a copy of the engine in settings.
    fn open_session(&self, cx: &App) -> Result<SpeechSession, SpeechError>;
}
