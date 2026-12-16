use std::{process::Command, rc::Rc, sync::Arc};

use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, Window,
    component::{
        ActiveTheme, Sizable,
        alert::Alert,
        button::{Button, ButtonVariants},
        group_box::{GroupBox, GroupBoxVariants},
        spinner::Spinner,
    },
    div,
    prelude::*,
    px,
};

use super::{
    LanguagePackStatus, MACOS_TRANSLATION_PROVIDER, MacosTranslationBackend,
    check_pair_availability,
};
use crate::settings::{
    AppSettings, ProviderChanged, ProviderPanel, ProviderSettings, SettingsWindow, matches_query,
    preferences::{ConfigFile, ProviderToggle},
};
use crate::translation::{Language, TranslationBackend, TranslationProvider};

const MACOS_TRANSLATION_KEYWORDS: &[&str] = &[
    "macOS Translation",
    "Apple Translation",
    "Translation Framework",
    "TranslationSession",
    "LanguageAvailability",
    "Translation Languages",
    "Translation Providers",
    "Offline Translation",
    "System Translation",
    "macos_translation",
];

const LANGUAGE_SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.Localization-Settings.extension";

const STATUS_PAIRS: [(Language, Language); 5] = [
    (Language::English, Language::Chinese),
    (Language::English, Language::Japanese),
    (Language::English, Language::Korean),
    (Language::English, Language::French),
    (Language::English, Language::German),
];

type AvailabilityChecker = Arc<dyn Fn(Language, Language) -> LanguagePackStatus + Send + Sync>;

enum AvailabilityState {
    Idle,
    Checking,
    Loaded(Vec<(Language, Language, LanguagePackStatus)>),
}

pub(crate) fn provider_settings(
    preferences: ConfigFile,
    cx: &mut Context<AppSettings>,
) -> Rc<dyn ProviderSettings> {
    let entity = cx.new(|_| MacosTranslationSettings::load(preferences));
    Rc::new(MacosTranslationProviderSettings(entity))
}

#[cfg(test)]
fn provider_settings_with_checker(
    preferences: ConfigFile,
    checker: impl Fn(Language, Language) -> LanguagePackStatus + Send + Sync + 'static,
    cx: &mut Context<AppSettings>,
) -> Rc<dyn ProviderSettings> {
    let entity = cx.new(|_| MacosTranslationSettings::with_checker(preferences, Arc::new(checker)));
    Rc::new(MacosTranslationProviderSettings(entity))
}

struct MacosTranslationProviderSettings(Entity<MacosTranslationSettings>);

impl ProviderSettings for MacosTranslationProviderSettings {
    fn provider(&self) -> &dyn TranslationProvider {
        &MACOS_TRANSLATION_PROVIDER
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
        #[cfg(not(test))]
        self.0.update(cx, |settings, cx| {
            if matches!(settings.availability, AvailabilityState::Idle) {
                settings.refresh_availability(cx);
            }
        });
        Box::new(MacosTranslationPanel(self.0.clone()))
    }
}

struct MacosTranslationSettings {
    toggle: ProviderToggle,
    open_settings_failed: bool,
    availability: AvailabilityState,
    checker: AvailabilityChecker,
}

impl EventEmitter<ProviderChanged> for MacosTranslationSettings {}

impl MacosTranslationSettings {
    fn load(preferences: ConfigFile) -> Self {
        Self::with_checker(preferences, Arc::new(check_pair_availability))
    }

    fn with_checker(preferences: ConfigFile, checker: AvailabilityChecker) -> Self {
        Self {
            toggle: ProviderToggle::load(&MACOS_TRANSLATION_PROVIDER, preferences),
            open_settings_failed: false,
            availability: AvailabilityState::Idle,
            checker,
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
        cx.emit(ProviderChanged(MACOS_TRANSLATION_PROVIDER.id()));
        cx.notify();
    }

    fn backend(&self) -> Option<Arc<dyn TranslationBackend>> {
        self.toggle
            .is_enabled()
            .then(|| Arc::new(MacosTranslationBackend::new()) as Arc<dyn TranslationBackend>)
    }

    fn open_language_settings(&mut self, cx: &mut Context<Self>) {
        let open = cx.background_executor().spawn(async move {
            Command::new("open")
                .arg(LANGUAGE_SETTINGS_URL)
                .status()
                .is_ok_and(|status| status.success())
        });
        cx.spawn(async move |settings, cx| {
            let opened = open.await;
            let _ = settings.update(cx, |settings, cx| {
                settings.open_settings_failed = !opened;
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_availability(&mut self, cx: &mut Context<Self>) {
        if matches!(self.availability, AvailabilityState::Checking) {
            return;
        }
        self.availability = AvailabilityState::Checking;
        cx.notify();

        let checker = self.checker.clone();
        let check = cx.background_executor().spawn(async move {
            STATUS_PAIRS
                .iter()
                .map(|&(src, dst)| (src, dst, checker(src, dst)))
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |settings, cx| {
            let results = check.await;
            let _ = settings.update(cx, |settings, cx| {
                settings.availability = AvailabilityState::Loaded(results);
                cx.notify();
            });
        })
        .detach();
    }
}

struct MacosTranslationPanel(Entity<MacosTranslationSettings>);

impl ProviderPanel for MacosTranslationPanel {
    fn has_match(&self, query: &str, _cx: &App) -> bool {
        matches_query(query, MACOS_TRANSLATION_KEYWORDS)
    }

    fn render(&self, _query: &str, cx: &App) -> AnyElement {
        let state = self.0.read(cx);
        let save_failed = state.toggle.save_failed();
        let open_settings_failed = state.open_settings_failed;
        let checking = matches!(state.availability, AvailabilityState::Checking);
        let availability_rows = match &state.availability {
            AvailabilityState::Loaded(rows) => Some(rows.clone()),
            AvailabilityState::Idle | AvailabilityState::Checking => None,
        };
        let muted = cx.theme().muted_foreground;
        let success = cx.theme().green;
        let entity_open = self.0.clone();
        let entity_refresh = self.0.clone();

        div()
            .id("macos-translation-settings")
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(
                GroupBox::new()
                    .id("macos-translation-overview")
                    .outline()
                    .title("System Translation")
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(12.))
                            .child(div().text_color(muted).child(
                                "Translates text offline using macOS's built-in Apple Translation framework. No API key or network request is required once offline language packs are installed.",
                            ))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .text_color(muted)
                                    .child(
                                        "1. Click Open Translation Languages below, or open System Settings → General → Language & Region → Translation Languages.",
                                    )
                                    .child(
                                        "2. Download the languages you need (for example, English (US) and Chinese, Simplified).",
                                    )
                                    .child(
                                        "3. Click Check Packs to verify the installed language packs.",
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        Button::new("macos-translation-open-settings")
                                            .outline()
                                            .small()
                                            .label("Open Translation Languages")
                                            .on_click(move |_, _, cx| {
                                                entity_open.update(cx, |settings, cx| {
                                                    settings.open_language_settings(cx);
                                                });
                                            }),
                                    )
                                    .child(
                                        Button::new("macos-translation-refresh")
                                            .ghost()
                                            .small()
                                            .label("Check Packs")
                                            .on_click(move |_, _, cx| {
                                                entity_refresh.update(cx, |settings, cx| {
                                                    settings.refresh_availability(cx);
                                                });
                                            }),
                                    ),
                            )
                            .when(open_settings_failed, |group| {
                                group.child(Alert::warning(
                                    "macos-translation-open-error",
                                    "Could not open macOS System Settings.",
                                ))
                            })
                            .when(save_failed, |group| {
                                group.child(Alert::warning(
                                    "macos-translation-save-error",
                                    "The setting is active for this session. Could not save it for next time.",
                                ))
                            }),
                    ),
            )
            .child(
                GroupBox::new()
                    .id("macos-translation-packs")
                    .outline()
                    .title("Offline Language Packs")
                    .child(if checking {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_color(muted)
                            .child(Spinner::new().small())
                            .child("Checking installed language packs...")
                            .into_any_element()
                    } else if let Some(rows) = availability_rows {
                        let any_unavailable_os = rows
                            .iter()
                            .any(|(_, _, status)| *status == LanguagePackStatus::UnavailableOs);
                        if any_unavailable_os {
                            Alert::warning(
                                "macos-translation-os-warning",
                                "macOS Translation requires macOS 26 or later for offline translation.",
                            )
                            .into_any_element()
                        } else {
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .children(rows.into_iter().map(|(src, dst, status)| {
                                    let (label, color) = match status {
                                        LanguagePackStatus::Installed => ("Installed", success),
                                        LanguagePackStatus::Supported => ("Not downloaded", muted),
                                        LanguagePackStatus::Unsupported => ("Unsupported", muted),
                                        LanguagePackStatus::UnavailableOs => ("Unavailable", muted),
                                    };
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(format!("{} ↔ {}", src.name(), dst.name()))
                                        .child(div().text_color(color).child(label))
                                }))
                                .into_any_element()
                        }
                    } else {
                        div()
                            .text_color(muted)
                            .child(
                                "Download language packs in System Settings → General → Language & Region → Translation Languages, then click Check Packs to verify.",
                            )
                            .into_any_element()
                    }),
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
    async fn macos_translation_panel_toggles_backend_matches_search_and_checks_packs(
        cx: &mut TestAppContext,
    ) {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("altumflow-settings-macos-trans-{unique}"));
        let config = ConfigFile::with_directory(dir.clone());
        let id = ProviderId("macos_translation");

        let (handle, view, settings) = open_settings_with(
            {
                let config = config.clone();
                move |cx| {
                    let providers = vec![provider_settings_with_checker(
                        config.clone(),
                        |src, dst| match (src, dst) {
                            (Language::English, Language::Chinese) => LanguagePackStatus::Installed,
                            _ => LanguagePackStatus::Supported,
                        },
                        cx,
                    )];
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
        type_search(handle, &view, "translation framework", cx);
        cx.update_window(handle, |_, window, cx| {
            assert!(
                window
                    .try_find("provider-enabled-macos_translation")
                    .is_some()
            );
            assert!(window.try_find("macos-translation-open-settings").is_some());
            assert!(window.try_find("macos-translation-refresh").is_some());
            window.click("macos-translation-refresh", cx);
            window.click("provider-enabled-macos_translation", cx);
        })
        .unwrap();
        cx.run_until_parked();

        assert!(!cx.update(|cx| settings.read(cx).provider_enabled(id, cx)));
        assert!(cx.update(|cx| settings.read(cx).backend(id, cx).is_none()));
        assert_eq!(
            config.load()["translators"]["macos_translation"]["enabled"].as_bool(),
            Some(false)
        );

        let _ = std::fs::remove_dir_all(dir);
    }
}
