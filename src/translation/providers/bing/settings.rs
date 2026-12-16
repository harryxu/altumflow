use std::{rc::Rc, sync::Arc};

use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, Window,
    component::{
        ActiveTheme,
        alert::Alert,
        group_box::{GroupBox, GroupBoxVariants},
    },
    div,
    prelude::*,
    px,
};

use super::{BING_PROVIDER, BingBackend};
use crate::settings::{
    AppSettings, ProviderChanged, ProviderPanel, ProviderSettings, SettingsWindow, matches_query,
    preferences::{ConfigFile, ProviderToggle},
};
use crate::translation::{TranslationBackend, TranslationProvider};

const BING_KEYWORDS: &[&str] = &[
    "Bing Translator",
    "Translation Providers",
    "Connection",
    "No API key required.",
    "bing",
];

pub(crate) fn provider_settings(
    preferences: ConfigFile,
    cx: &mut Context<AppSettings>,
) -> Rc<dyn ProviderSettings> {
    let entity = cx.new(|_| BingSettings::load(preferences));
    Rc::new(BingProviderSettings(entity))
}

struct BingProviderSettings(Entity<BingSettings>);

impl ProviderSettings for BingProviderSettings {
    fn provider(&self) -> &dyn TranslationProvider {
        &BING_PROVIDER
    }

    fn is_enabled(&self, cx: &App) -> bool {
        self.0.read(cx).is_enabled()
    }

    fn set_enabled(&self, enabled: bool, cx: &mut App) {
        self.0
            .update(cx, |settings, cx| settings.set_enabled(enabled, cx));
    }

    fn backend(&self, cx: &App) -> Option<Arc<dyn TranslationBackend>> {
        self.0.read(cx).backend()
    }

    fn subscribe_changes(&self, cx: &mut Context<AppSettings>) {
        cx.subscribe(&self.0, |_, _, event: &ProviderChanged, cx| {
            cx.emit(*event);
        })
        .detach();
    }

    fn open_panel(
        &self,
        _: &mut Window,
        cx: &mut Context<SettingsWindow>,
    ) -> Box<dyn ProviderPanel> {
        cx.observe(&self.0, |_, _, cx| cx.notify()).detach();
        Box::new(BingPanel(self.0.clone()))
    }
}

struct BingPanel(Entity<BingSettings>);

impl ProviderPanel for BingPanel {
    fn has_match(&self, query: &str, _: &App) -> bool {
        BingSettings::has_match(query)
    }

    fn render(&self, query: &str, cx: &App) -> AnyElement {
        BingSettings::render_panel(&self.0, query, cx).into_any_element()
    }
}

struct BingSettings {
    toggle: ProviderToggle,
    backend: Arc<dyn TranslationBackend>,
}

impl EventEmitter<ProviderChanged> for BingSettings {}

impl BingSettings {
    fn load(preferences: ConfigFile) -> Self {
        Self {
            toggle: ProviderToggle::load(&BING_PROVIDER, preferences),
            backend: Arc::new(BingBackend::new()),
        }
    }

    fn is_enabled(&self) -> bool {
        self.toggle.is_enabled()
    }

    fn backend(&self) -> Option<Arc<dyn TranslationBackend>> {
        self.toggle.is_enabled().then(|| self.backend.clone())
    }

    fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.toggle.set_enabled(enabled);
        cx.emit(ProviderChanged(BING_PROVIDER.id()));
        cx.notify();
    }

    fn has_match(query: &str) -> bool {
        matches_query(query, BING_KEYWORDS)
    }

    fn render_panel(entity: &Entity<Self>, query: &str, cx: &App) -> impl IntoElement {
        let show_connection = matches_query(query, BING_KEYWORDS);
        let save_failed = entity.read(cx).toggle.save_failed();
        let muted = cx.theme().muted_foreground;

        div()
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
