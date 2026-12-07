use std::sync::Arc;

use gpui::{
    Context, EventEmitter, FontWeight, Window,
    component::{ActiveTheme, alert::Alert, switch::Switch},
    div,
    prelude::*,
    px,
};

use crate::translation::{Provider, TranslationBackend, bing::BingBackend};

use super::{ProviderChanged, heading, preferences::PreferenceFile};

const LABEL: &str = "Enable Bing Translator";

pub(super) struct BingSettings {
    enabled: bool,
    backend: Arc<BingBackend>,
    preferences: PreferenceFile,
    save_failed: bool,
}

impl EventEmitter<ProviderChanged> for BingSettings {}

impl BingSettings {
    pub(super) fn load() -> Self {
        let preferences = PreferenceFile::new("bing.json");
        let enabled = preferences
            .load()
            .and_then(|saved| saved["enabled"].as_bool())
            .unwrap_or(false);
        Self {
            enabled,
            backend: Arc::new(BingBackend::new()),
            preferences,
            save_failed: false,
        }
    }

    pub(super) fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub(super) fn backend(&self) -> Option<Arc<dyn TranslationBackend>> {
        self.enabled
            .then(|| self.backend.clone() as Arc<dyn TranslationBackend>)
    }

    fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.enabled = enabled;
        self.save_failed = self
            .preferences
            .save(&serde_json::json!({"enabled": self.enabled}))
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
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(LABEL))
                    .child(
                        Switch::new("bing-enabled")
                            .checked(self.enabled)
                            .accessibility_label(LABEL)
                            .on_change(cx.listener(|settings, enabled: &bool, _, cx| {
                                settings.set_enabled(*enabled, cx);
                            })),
                    ),
            )
            .child(div().text_color(muted).child("No API key required."))
            .when(self.save_failed, |panel| {
                panel.child(Alert::warning(
                    "bing-save",
                    "Could not save the Bing Translator preference.",
                ))
            })
    }
}
