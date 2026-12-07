use std::sync::Arc;

use gpui::{
    App, Context, CursorStyle, Entity, EventEmitter, FocusHandle, FontWeight, KeyBinding, Window,
    actions, div, prelude::*, px,
};

use crate::{
    popup::{Colors, Icon, activate, control, icon},
    source_input::SourceInput,
    translation::{
        Provider, TranslationBackend,
        google::{FreeGoogleBackend, GoogleBackend},
    },
};

use super::preferences::PreferenceFile;

const GOOGLE_CREDENTIAL: &str = "io.github.harryxu.Altumflow/google-cloud-translation";
const API_LIBRARY: &str = "https://console.cloud.google.com/apis/library/translate.googleapis.com";
const CREDENTIALS: &str = "https://console.cloud.google.com/apis/credentials";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Cloud,
    Free,
}

impl Mode {
    const ALL: [Self; 2] = [Self::Cloud, Self::Free];

    fn label(self) -> &'static str {
        match self {
            Self::Cloud => "Google Cloud Translation API",
            Self::Free => "Free Google Translate API",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Cloud => "cloud",
            Self::Free => "free",
        }
    }
}

pub(super) struct GoogleSettingsChanged;

impl EventEmitter<GoogleSettingsChanged> for GoogleSettings {}

pub(super) struct GoogleSettings {
    enabled: bool,
    mode: Mode,
    preferences: PreferenceFile,
    preferences_save_failed: bool,
    google: Option<Arc<GoogleBackend>>,
    key_is_persistent: bool,
    cloud_credentials_loaded: bool,
    busy: bool,
    status: Option<&'static str>,
}

impl GoogleSettings {
    pub(super) fn load(cx: &mut Context<Self>) -> Self {
        let preferences = PreferenceFile::new("google.json");
        let saved = preferences.load().unwrap_or_default();
        let enabled = saved["enabled"].as_bool().unwrap_or(true);
        let mode = if saved["mode"].as_str() == Some(Mode::Free.key()) {
            Mode::Free
        } else {
            Mode::Cloud
        };
        let mut settings = Self {
            enabled,
            mode,
            preferences,
            preferences_save_failed: false,
            google: None,
            key_is_persistent: false,
            cloud_credentials_loaded: false,
            busy: false,
            status: None,
        };
        if mode == Mode::Cloud {
            settings.load_cloud_credentials(cx);
        }
        settings
    }

    fn load_cloud_credentials(&mut self, cx: &mut Context<Self>) {
        if self.cloud_credentials_loaded {
            return;
        }
        self.cloud_credentials_loaded = true;
        self.busy = true;
        let read = cx.read_credentials(GOOGLE_CREDENTIAL);
        cx.spawn(async move |settings, cx| {
            let backend = read
                .await
                .ok()
                .flatten()
                .and_then(|(_, password)| String::from_utf8(password).ok())
                .and_then(GoogleBackend::new)
                .map(Arc::new);
            let _ = settings.update(cx, |settings, cx| {
                settings.key_is_persistent = backend.is_some();
                settings.replace_google(backend, cx);
                settings.busy = false;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub(super) fn backend(&self) -> Option<Arc<dyn TranslationBackend>> {
        if !self.enabled {
            return None;
        }
        match self.mode {
            Mode::Cloud => self
                .google
                .clone()
                .map(|backend| backend as Arc<dyn TranslationBackend>),
            Mode::Free => Some(Arc::new(FreeGoogleBackend::new())),
        }
    }

    fn set_preferences(&mut self, enabled: bool, mode: Mode, cx: &mut Context<Self>) {
        if self.enabled == enabled && self.mode == mode && !self.preferences_save_failed {
            return;
        }
        let previous = self.enabled.then_some(self.mode);
        self.enabled = enabled;
        self.mode = mode;
        if mode == Mode::Cloud {
            self.load_cloud_credentials(cx);
        }
        self.preferences_save_failed = self
            .preferences
            .save(&serde_json::json!({
                "enabled": self.enabled,
                "mode": self.mode.key(),
            }))
            .is_err();
        if previous != self.enabled.then_some(self.mode) {
            cx.emit(GoogleSettingsChanged);
        }
        cx.notify();
    }

    fn replace_google(&mut self, backend: Option<Arc<GoogleBackend>>, cx: &mut Context<Self>) {
        if self.google != backend {
            self.google = backend;
            if self.enabled && self.mode == Mode::Cloud {
                cx.emit(GoogleSettingsChanged);
            }
        }
    }

    fn save(&mut self, key: String, cx: &mut Context<Self>) -> bool {
        if self.busy {
            return false;
        }
        let Some(backend) = GoogleBackend::new(key).map(Arc::new) else {
            self.status = Some("Enter a valid Google Cloud API key.");
            cx.notify();
            return false;
        };
        self.busy = true;
        self.status = None;
        let write = cx.write_credentials(GOOGLE_CREDENTIAL, "google-cloud", backend.api_key());
        cx.spawn(async move |settings, cx| {
            let stored = write.await.is_ok();
            let _ = settings.update(cx, |settings, cx| {
                settings.replace_google(Some(backend), cx);
                settings.key_is_persistent |= stored;
                settings.busy = false;
                settings.status = Some(if stored {
                    "API key saved."
                } else {
                    "Keyring unavailable. This key is active for this session."
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
        true
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.google.is_none() {
            return;
        }
        if !self.key_is_persistent {
            self.replace_google(None, cx);
            self.status = Some("API key removed.");
            cx.notify();
            return;
        }
        self.busy = true;
        let delete = cx.delete_credentials(GOOGLE_CREDENTIAL);
        cx.spawn(async move |settings, cx| {
            let removed = delete.await.is_ok();
            let _ = settings.update(cx, |settings, cx| {
                if removed {
                    settings.replace_google(None, cx);
                    settings.key_is_persistent = false;
                }
                settings.busy = false;
                settings.status = Some(if removed {
                    "API key removed."
                } else {
                    "Could not remove the API key from the keyring."
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

actions!(google_settings, [SaveGoogleKey, CloseModeMenu]);

pub(super) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("enter", SaveGoogleKey, Some("SecretInput")),
        KeyBinding::new("escape", CloseModeMenu, Some("GoogleModeMenu")),
    ]);
}

pub(super) struct GooglePanel {
    credentials: Entity<GoogleSettings>,
    key_input: Entity<SourceInput>,
    mode_menu_open: bool,
    mode_focus: FocusHandle,
}

impl GooglePanel {
    pub(super) fn new(
        credentials: Entity<GoogleSettings>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let color = Colors::for_appearance(window.appearance());
        let key_input = cx.new(|cx| {
            let mut input =
                SourceInput::secret("Google Cloud API key", "Enter Google Cloud API key", cx);
            input.set_colors(color.muted, color.accent, color.selection);
            input
        });
        cx.observe_window_appearance(window, |view: &mut GooglePanel, window, cx| {
            let color = Colors::for_appearance(window.appearance());
            view.key_input.update(cx, |input, cx| {
                input.set_colors(color.muted, color.accent, color.selection);
                cx.notify();
            });
        })
        .detach();
        cx.observe(&credentials, |_, _, cx| cx.notify()).detach();
        Self {
            credentials,
            key_input,
            mode_menu_open: false,
            mode_focus: cx.focus_handle().tab_stop(true),
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.key_input.read(cx);
        if input.is_composing() || self.credentials.read(cx).busy {
            return;
        }
        let key = input.text.trim().to_owned();
        if self
            .credentials
            .update(cx, |settings, cx| settings.save(key, cx))
        {
            self.key_input
                .update(cx, |input, cx| input.reset(String::new(), window, cx));
        }
    }
}

impl GooglePanel {
    fn cloud_settings(&self, color: Colors, cx: &Context<Self>) -> impl IntoElement + use<> {
        let settings = self.credentials.read(cx);
        let configured = settings.google.is_some();
        let busy = settings.busy;
        let status = if busy {
            "Working…"
        } else {
            settings.status.unwrap_or(if configured {
                "API key configured."
            } else {
                "No API key configured."
            })
        };
        div()
            .id("google-cloud-settings")
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(
                div().flex().flex_col().gap(px(8.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Google Cloud API key"))
                    .child(
                        div()
                            .bg(color.panel)
                            .rounded(px(6.))
                            .px(px(8.))
                            .py(px(4.))
                            .child(self.key_input.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(color.muted)
                            .child(status),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(activate(
                                control("save-key", "Save API key", color)
                                    .bg(color.panel)
                                    .tab_index(0)
                                    .tab_stop(!busy),
                                cx.listener(|settings, _: &(), window, cx| {
                                    settings.save(window, cx)
                                }),
                            ))
                            .when(configured, |row| {
                                row.child(activate(
                                    control("remove-key", "Remove API key", color)
                                        .tab_index(0)
                                        .tab_stop(!busy),
                                    cx.listener(|view, _: &(), _, cx| {
                                        view.credentials.update(cx, GoogleSettings::remove)
                                    }),
                                ))
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .border_t_1()
                    .border_color(color.separator)
                    .pt(px(16.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Set up Google Cloud"))
                    .child(
                        div().text_color(color.muted).child(
                            "1. Select or create a Google Cloud project, enable billing, then enable Cloud Translation.",
                        ),
                    )
                    .child(browser_link("enable-translation", "Open Cloud Translation API", API_LIBRARY, color))
                    .child(
                        div().text_color(color.muted).child(
                            "2. In Credentials, choose Create credentials, then API key. Restrict the key to Cloud Translation API.",
                        ),
                    )
                    .child(browser_link("create-key", "Open Google Cloud Credentials", CREDENTIALS, color))
                    .child(div().text_color(color.muted).child("3. Paste the API key above and save it."))
            )
    }
}

fn browser_link(
    id: &'static str,
    label: &'static str,
    url: &'static str,
    color: Colors,
) -> impl IntoElement {
    activate(
        control(id, label, color)
            .self_start()
            .role(gpui::accesskit::Role::Link)
            .tab_index(0)
            .cursor(CursorStyle::PointingHand)
            .text_color(color.accent)
            .underline(),
        move |_, _, cx| cx.open_url(url),
    )
}

impl Render for GooglePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let color = Colors::for_appearance(cx.window_appearance());
        let settings = self.credentials.read(cx);
        let enabled = settings.enabled;
        let mode = settings.mode;
        let open = self.mode_menu_open;
        let toggle = activate(
            div()
                .id("google-enabled")
                .role(gpui::accesskit::Role::Switch)
                .aria_label("Enable Google Translate")
                .aria_toggled(if enabled {
                    gpui::accesskit::Toggled::True
                } else {
                    gpui::accesskit::Toggled::False
                })
                .tab_index(0)
                .cursor(CursorStyle::PointingHand)
                .h(px(32.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(6.))
                .focus_visible(move |style| style.bg(color.selection))
                .child(if enabled { "On" } else { "Off" })
                .child(
                    div()
                        .w(px(36.))
                        .h(px(20.))
                        .rounded_full()
                        .p(px(3.))
                        .flex()
                        .items_center()
                        .bg(if enabled { color.accent } else { color.muted })
                        .when(enabled, |track| track.justify_end())
                        .child(div().size(px(14.)).rounded_full().bg(color.base)),
                ),
            cx.listener(move |view, _: &(), _, cx| {
                view.credentials.update(cx, |settings, cx| {
                    settings.set_preferences(!settings.enabled, settings.mode, cx);
                });
            }),
        );
        let mode_options = div()
            .id("google-mode-options")
            .role(gpui::accesskit::Role::ListBox)
            .aria_label("Google Translate API modes")
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(4.))
            .bg(color.panel)
            .rounded(px(6.))
            .children(Mode::ALL.map(|option| {
                activate(
                    control(
                        ("google-mode-option", option as usize),
                        option.label(),
                        color,
                    )
                    .role(gpui::accesskit::Role::ListBoxOption)
                    .aria_selected(option == mode)
                    .tab_index(0)
                    .py(px(6.))
                    .when(option == mode, |row| row.bg(color.selection)),
                    cx.listener(move |view, _: &(), window, cx| {
                        view.credentials.update(cx, |settings, cx| {
                            settings.set_preferences(settings.enabled, option, cx);
                        });
                        view.close_mode_menu(window, cx);
                    }),
                )
            }));

        div()
            .id("google-settings")
            .flex()
            .flex_col()
            .gap(px(16.))
            .on_action(cx.listener(|view, _: &SaveGoogleKey, window, cx| view.save(window, cx)))
            .on_action(cx.listener(|view, _: &CloseModeMenu, window, cx| {
                cx.stop_propagation();
                view.close_mode_menu(window, cx);
            }))
            .child(super::heading(Provider::Google.name()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Enable Google Translate"),
                    )
                    .child(toggle),
            )
            .child(
                div()
                    .id("google-mode-field")
                    .when(open, |field| field.key_context("GoogleModeMenu"))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("API mode"))
                    .child(activate(
                        control("google-mode", mode.label(), color)
                            .track_focus(&self.mode_focus)
                            .aria_label(format!("API mode, {}", mode.label()))
                            .aria_expanded(open)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .h(px(34.))
                            .bg(color.panel)
                            .child(icon(Icon::Chevron, color.muted)),
                        cx.listener(|view, _: &(), _, cx| {
                            view.mode_menu_open = !view.mode_menu_open;
                            cx.notify();
                        }),
                    ))
                    .when(open, |field| field.child(mode_options)),
            )
            .when(settings.preferences_save_failed, |panel| {
                panel.child(
                    div().text_color(color.muted).child(
                        "The changes apply to this session. Could not save them for next time.",
                    ),
                )
            })
            .when(mode == Mode::Cloud, |panel| {
                panel.child(self.cloud_settings(color, cx))
            })
            .when(mode == Mode::Free, |panel| {
                panel.child(
                    div().text_color(color.muted).child(
                        "Uses an unofficial Google Translate endpoint. No API key is required.",
                    ),
                )
            })
    }
}

impl GooglePanel {
    fn close_mode_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mode_menu_open = false;
        self.mode_focus.focus(window, cx);
        cx.notify();
    }
}
