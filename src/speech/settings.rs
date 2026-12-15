//! GPUI contracts for selecting and configuring one speech provider at a time.

use std::sync::Arc;

use gpui_kit::{AnyView, App, Window};

use super::{SpeechBackend, SpeechError, SpeechProvider, SpeechProviderId};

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
    fn open_panel(&self, window: &mut Window, cx: &mut App) -> AnyView;

    /// Check prerequisites only when Speak is clicked, never to enable the button.
    /// Return a lightweight backend or an actionable configuration error without I/O.
    fn backend(&self, cx: &App) -> Result<Arc<dyn SpeechBackend>, SpeechError>;
}
