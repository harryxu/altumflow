use std::sync::Arc;

use gpui::{
    Context, Entity, EventEmitter, FontWeight, Window,
    base::Disableable,
    component::{
        ActiveTheme, IndexPath, Sizable,
        alert::Alert,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
        select::{Select, SelectEvent, SelectState},
        separator::Separator,
        switch::Switch,
    },
    div,
    prelude::*,
    px,
};

use crate::{
    desktop::MAX_SOURCE_BYTES,
    translation::{
        Provider, TranslationBackend,
        google::{FreeGoogleBackend, GoogleBackend},
    },
    ui::SelectOption,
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

type ModeSelect = SelectState<Vec<SelectOption<Mode>>>;

pub(super) struct GooglePanel {
    credentials: Entity<GoogleSettings>,
    key_input: Entity<InputState>,
    mode: Entity<ModeSelect>,
}

impl GooglePanel {
    pub(super) fn new(
        credentials: Entity<GoogleSettings>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let key_input = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("Enter Google Cloud API key")
                .validate(|key, _| key.len() <= MAX_SOURCE_BYTES)
        });
        cx.subscribe_in(
            &key_input,
            window,
            |view: &mut Self, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { shift: false, .. }) {
                    view.save(window, cx);
                }
            },
        )
        .detach();

        let selected = credentials.read(cx).mode;
        let mode = cx.new(|cx| {
            SelectState::new(
                Mode::ALL
                    .map(|mode| SelectOption {
                        label: mode.label(),
                        value: mode,
                    })
                    .to_vec(),
                Some(IndexPath::new(selected as usize)),
                window,
                cx,
            )
        });
        cx.subscribe(&mode, |view: &mut Self, _, event, cx| {
            if let SelectEvent::Confirm(Some(mode)) = event {
                view.credentials.update(cx, |settings, cx| {
                    settings.set_preferences(settings.enabled, *mode, cx);
                });
            }
        })
        .detach();
        cx.observe(&credentials, |_, _, cx| cx.notify()).detach();
        Self {
            credentials,
            key_input,
            mode,
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.key_input.read(cx);
        if input.is_composing() || self.credentials.read(cx).busy {
            return;
        }
        let key = input.value().trim().to_owned();
        if self
            .credentials
            .update(cx, |settings, cx| settings.save(key, cx))
        {
            self.key_input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
    }
}

impl GooglePanel {
    fn cloud_settings(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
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
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Google Cloud API key"))
                    .child(
                        Input::new(&self.key_input)
                            .aria_label("Google Cloud API key")
                            .on_paste({
                                let input = self.key_input.clone();
                                move |clipboard, window, cx| {
                                    let Some(text) = clipboard.text() else { return false };
                                    let key = text.replace(['\r', '\n'], "");
                                    input.update(cx, |input, cx| {
                                        let available = MAX_SOURCE_BYTES
                                            .saturating_sub(input.value().len() - input.selected_range().len());
                                        let end = key.floor_char_boundary(key.len().min(available));
                                        input.replace(&key[..end], window, cx);
                                    });
                                    true
                                }
                            }),
                    )
                    .child(div().text_size(px(13.)).text_color(muted).child(status))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                Button::new("save-key")
                                    .label("Save API key")
                                    .primary()
                                    .small()
                                    .disabled(busy)
                                    .on_click(cx.listener(|view, _, window, cx| view.save(window, cx))),
                            )
                            .when(configured, |row| {
                                row.child(
                                    Button::new("remove-key")
                                        .label("Remove API key")
                                        .small()
                                        .disabled(busy)
                                        .on_click(cx.listener(|view, _, _, cx| {
                                            view.credentials.update(cx, GoogleSettings::remove)
                                        })),
                                )
                            }),
                    ),
            )
            .child(Separator::horizontal())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Set up Google Cloud"))
                    .child(
                        div().text_color(muted).child(
                            "1. Select or create a Google Cloud project, enable billing, then enable Cloud Translation.",
                        ),
                    )
                    .child(setup_link("enable-translation", "Open Cloud Translation API", API_LIBRARY))
                    .child(
                        div().text_color(muted).child(
                            "2. In Credentials, choose Create credentials, then API key. Restrict the key to Cloud Translation API.",
                        ),
                    )
                    .child(setup_link("create-key", "Open Google Cloud Credentials", CREDENTIALS))
                    .child(div().text_color(muted).child("3. Paste the API key above and save it.")),
            )
    }
}

impl Render for GooglePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let settings = self.credentials.read(cx);
        let enabled = settings.enabled;
        let mode = settings.mode;
        div()
            .id("google-settings")
            .flex()
            .flex_col()
            .gap(px(16.))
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
                    .child(
                        Switch::new("google-enabled")
                            .checked(enabled)
                            .accessibility_label("Enable Google Translate")
                            .on_change(cx.listener(|view, enabled: &bool, _, cx| {
                                view.credentials.update(cx, |settings, cx| {
                                    settings.set_preferences(*enabled, settings.mode, cx);
                                });
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("API mode"))
                    .child(
                        Select::new(&self.mode)
                            .id("google-mode")
                            .accessibility_label("API mode"),
                    ),
            )
            .when(settings.preferences_save_failed, |panel| {
                panel.child(Alert::warning(
                    "google-save",
                    "The changes apply to this session. Could not save them for next time.",
                ))
            })
            .when(mode == Mode::Cloud, |panel| {
                panel.child(self.cloud_settings(cx))
            })
            .when(mode == Mode::Free, |panel| {
                panel.child(
                    div().text_color(muted).child(
                        "Uses an unofficial Google Translate endpoint. No API key is required.",
                    ),
                )
            })
    }
}

fn setup_link(id: &'static str, label: &'static str, url: &'static str) -> Button {
    Button::new(id)
        .role(gpui::accesskit::Role::Link)
        .label(label)
        .link()
        .small()
        .self_start()
        .on_click(move |_, _, cx| cx.open_url(url))
}
