use std::sync::Arc;

use gpui::{
    App, Context, Entity, EventEmitter,
    component::{
        ActiveTheme,
        alert::Alert,
        group_box::{GroupBox, GroupBoxVariants},
    },
    div,
    prelude::*,
    px,
};

use crate::translation::{Provider, TranslationBackend, bing::BingBackend};

use super::{ProviderChanged, matches_query, preferences::ConfigFile};

const BING_KEYWORDS: &[&str] = &[
    "Bing Translator",
    "Translation Providers",
    "Connection",
    "No API key required.",
    "bing",
];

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
    pub(super) fn has_match(query: &str) -> bool {
        matches_query(query, BING_KEYWORDS)
    }

    pub(super) fn render_panel(
        entity: &Entity<Self>,
        query: &str,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let save_failed = entity.read(cx).save_failed;
        let show_connection = Self::has_match(query);
        div()
            .id("bing-settings")
            .flex()
            .flex_col()
            .gap(px(20.))
            .when(show_connection, |panel| {
                panel.child(
                    GroupBox::new()
                        .id("bing-connection")
                        .outline()
                        .title("Connection")
                        .child(div().text_color(muted).child("No API key required."))
                        .when(save_failed, |group| {
                            group.child(Alert::warning(
                                "bing-save",
                                "Could not save the Bing Translator preference.",
                            ))
                        }),
                )
            })
    }
}
