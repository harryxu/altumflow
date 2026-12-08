use std::sync::Arc;

use gpui::{
    Context, EventEmitter, Window,
    component::{ActiveTheme, alert::Alert},
    div,
    prelude::*,
    px,
};

use crate::translation::{Provider, TranslationBackend, bing::BingBackend};

use super::{ProviderChanged, heading, preferences::ConfigFile};

pub(super) struct BingSettings {
    enabled: bool,
    backend: Arc<dyn TranslationBackend>,
    preferences: ConfigFile,
    save_failed: bool,
}

impl EventEmitter<ProviderChanged> for BingSettings {}

impl BingSettings {
    pub(super) fn load(preferences: ConfigFile) -> Self {
        let enabled = preferences.load()["translators"]["bing"]["enabled"]
            .as_bool()
            .unwrap_or(false);
        Self {
            enabled,
            backend: Arc::new(BingBackend::new()),
            preferences,
            save_failed: false,
        }
    }

    #[cfg(test)]
    pub(super) fn use_test_backend(&mut self, backend: Arc<dyn TranslationBackend>) {
        self.enabled = true;
        self.backend = backend;
    }

    pub(super) fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub(super) fn backend(&self) -> Option<Arc<dyn TranslationBackend>> {
        self.enabled.then(|| self.backend.clone())
    }

    pub(super) fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.enabled = enabled;
        self.save_failed = self
            .preferences
            .save_section(
                &["translators", "bing"],
                serde_json::json!({"enabled": self.enabled}),
            )
            .is_err();
        cx.emit(ProviderChanged(Provider::Bing));
        cx.notify();
    }
}

impl Render for BingSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(heading(Provider::Bing.name()))
            .child(div().text_color(muted).child("No API key required."))
            .when(self.save_failed, |panel| {
                panel.child(Alert::warning(
                    "bing-save",
                    "Could not save the Bing Translator preference.",
                ))
            })
    }
}
