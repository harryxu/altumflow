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

use super::{MACOS_DICTIONARY_PROVIDER, MacosDictionaryBackend};
use crate::settings::{
    AppSettings, ProviderChanged, ProviderPanel, ProviderSettings, SettingsWindow, matches_query,
    preferences::{ConfigFile, ProviderToggle},
};
use crate::translation::{TranslationBackend, TranslationProvider};

const MACOS_DICTIONARY_KEYWORDS: &[&str] = &[
    "macOS Dictionary",
    "Apple Dictionary",
    "Dictionary",
    "Translation Providers",
    "Offline Dictionary",
    "System Dictionary",
    "macos_dictionary",
];

pub(crate) fn provider_settings(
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::tests::{open_settings_with, type_search};
    use crate::translation::ProviderId;
    use gpui::{TestAppContext, test::TestWindowExt};

    #[gpui::test]
    async fn macos_dictionary_panel_toggles_backend_and_matches_search(cx: &mut TestAppContext) {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("altumflow-settings-macos-dict-{unique}"));
        let config = ConfigFile::with_directory(dir.clone());
        let id = ProviderId("macos_dictionary");

        let (handle, view, settings) = open_settings_with(
            {
                let config = config.clone();
                move |cx| {
                    let providers = vec![provider_settings(config.clone(), cx)];
                    AppSettings::with_providers(config, providers, cx)
                }
            },
            cx,
        )
        .await;

        assert!(cx.update(|cx| settings.read(cx).provider_enabled(id, cx)));
        assert!(cx.update(|cx| settings.read(cx).backend(id, cx).is_some()));

        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
        })
        .unwrap();
        type_search(handle, &view, "dictionary", cx);
        cx.update_window(handle, |_, window, cx| {
            assert!(
                window
                    .try_find("provider-enabled-macos_dictionary")
                    .is_some()
            );
            assert!(window.try_find("macos-dictionary-open-app").is_some());
            window.click("provider-enabled-macos_dictionary", cx);
        })
        .unwrap();
        cx.run_until_parked();

        assert!(!cx.update(|cx| settings.read(cx).provider_enabled(id, cx)));
        assert!(cx.update(|cx| settings.read(cx).backend(id, cx).is_none()));
        assert_eq!(
            config.load()["translators"]["macos_dictionary"]["enabled"].as_bool(),
            Some(false)
        );

        let _ = std::fs::remove_dir_all(dir);
    }
}
