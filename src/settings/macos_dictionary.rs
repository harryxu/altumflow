use std::{process::Command, rc::Rc, sync::Arc};

use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, Window,
    component::{
        ActiveTheme, Sizable,
        alert::Alert,
        button::Button,
        group_box::{GroupBox, GroupBoxVariants},
    },
    div,
    prelude::*,
    px,
};

use crate::translation::{
    TranslationBackend, TranslationProvider,
    macos_dictionary::{MACOS_DICTIONARY_PROVIDER, MacosDictionaryBackend},
};

use super::{
    AppSettings, ProviderChanged, ProviderPanel, ProviderSettings, SettingsWindow, matches_query,
    preferences::{ConfigFile, ProviderToggle},
};

const MACOS_DICTIONARY_KEYWORDS: &[&str] = &[
    "macOS Dictionary",
    "Apple Dictionary",
    "Dictionary",
    "Translation Providers",
    "Offline Dictionary",
    "System Dictionary",
    "macos_dictionary",
];

pub(super) fn provider_settings(
    preferences: ConfigFile,
    cx: &mut Context<AppSettings>,
) -> Rc<dyn ProviderSettings> {
    let entity = cx.new(|_| MacosDictionarySettings::load(preferences));
    Rc::new(MacosDictionaryProviderSettings(entity))
}

struct MacosDictionaryProviderSettings(Entity<MacosDictionarySettings>);

impl ProviderSettings for MacosDictionaryProviderSettings {
    fn provider(&self) -> &dyn TranslationProvider {
        &MACOS_DICTIONARY_PROVIDER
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
        _window: &mut Window,
        cx: &mut Context<SettingsWindow>,
    ) -> Box<dyn ProviderPanel> {
        cx.observe(&self.0, |_, _, cx| cx.notify()).detach();
        Box::new(MacosDictionaryPanel(self.0.clone()))
    }
}

struct MacosDictionarySettings {
    toggle: ProviderToggle,
    open_app_failed: bool,
}

impl EventEmitter<ProviderChanged> for MacosDictionarySettings {}

impl MacosDictionarySettings {
    fn load(preferences: ConfigFile) -> Self {
        Self {
            toggle: ProviderToggle::load(&MACOS_DICTIONARY_PROVIDER, preferences),
            open_app_failed: false,
        }
    }

    fn is_enabled(&self) -> bool {
        self.toggle.is_enabled()
    }

    fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.toggle.is_enabled() == enabled && !self.toggle.save_failed() {
            return;
        }
        self.toggle.set_enabled(enabled);
        cx.emit(ProviderChanged(MACOS_DICTIONARY_PROVIDER.id()));
        cx.notify();
    }

    fn backend(&self) -> Option<Arc<dyn TranslationBackend>> {
        self.toggle
            .is_enabled()
            .then(|| Arc::new(MacosDictionaryBackend::new()) as Arc<dyn TranslationBackend>)
    }

    fn open_dictionary_app(&mut self, cx: &mut Context<Self>) {
        let open = cx.background_executor().spawn(async move {
            Command::new("open")
                .args(["-a", "Dictionary"])
                .status()
                .is_ok_and(|status| status.success())
        });
        cx.spawn(async move |settings, cx| {
            let opened = open.await;
            let _ = settings.update(cx, |settings, cx| {
                settings.open_app_failed = !opened;
                cx.notify();
            });
        })
        .detach();
    }
}

struct MacosDictionaryPanel(Entity<MacosDictionarySettings>);

impl ProviderPanel for MacosDictionaryPanel {
    fn has_match(&self, query: &str, _cx: &App) -> bool {
        matches_query(query, MACOS_DICTIONARY_KEYWORDS)
    }

    fn render(&self, _query: &str, cx: &App) -> AnyElement {
        let state = self.0.read(cx);
        let save_failed = state.toggle.save_failed();
        let open_app_failed = state.open_app_failed;
        let muted = cx.theme().muted_foreground;
        let entity = self.0.clone();

        div()
            .id("macos-dictionary-settings")
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(
                GroupBox::new()
                    .id("macos-dictionary-overview")
                    .outline()
                    .title("System Dictionary")
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(12.))
                            .child(
                                div().text_color(muted).child(
                                    "Looks up words offline using the dictionaries enabled in macOS Dictionary.app, following their configured order.",
                                ),
                            )
                            .child(
                                div().flex().child(
                                    Button::new("macos-dictionary-open-app")
                                        .outline()
                                        .small()
                                        .label("Open Dictionary")
                                        .on_click(move |_, _, cx| {
                                            entity.update(cx, |settings, cx| {
                                                settings.open_dictionary_app(cx);
                                            });
                                        }),
                                ),
                            )
                            .when(open_app_failed, |group| {
                                group.child(Alert::warning(
                                    "macos-dictionary-open-error",
                                    "Could not open macOS Dictionary.app.",
                                ))
                            })
                            .when(save_failed, |group| {
                                group.child(Alert::warning(
                                    "macos-dictionary-save-error",
                                    "The setting is active for this session. Could not save it for next time.",
                                ))
                            }),
                    ),
            )
            .into_any_element()
    }
}
