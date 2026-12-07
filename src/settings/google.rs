use std::sync::Arc;

use gpui::{
    App, Context, CursorStyle, Entity, EventEmitter, FontWeight, KeyBinding, Window, actions, div,
    prelude::*, px,
};

use crate::{
    popup::{Colors, activate, control},
    source_input::SourceInput,
    translation::{Provider, TranslationBackend, google::GoogleBackend},
};

const GOOGLE_CREDENTIAL: &str = "io.github.harryxu.Altumflow/google-cloud-translation";
const API_LIBRARY: &str = "https://console.cloud.google.com/apis/library/translate.googleapis.com";
const CREDENTIALS: &str = "https://console.cloud.google.com/apis/credentials";

actions!(google_settings, [SaveGoogleKey]);

pub(super) fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("enter", SaveGoogleKey, Some("SecretInput"))]);
}

pub(super) struct GoogleCredentialsChanged;

impl EventEmitter<GoogleCredentialsChanged> for GoogleSettings {}

pub(super) struct GoogleSettings {
    google: Option<Arc<GoogleBackend>>,
    key_is_persistent: bool,
    busy: bool,
    status: Option<&'static str>,
}

impl GoogleSettings {
    pub(super) fn load(cx: &mut Context<Self>) -> Self {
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
        Self {
            google: None,
            key_is_persistent: false,
            busy: true,
            status: None,
        }
    }

    pub(super) fn backend(&self) -> Option<Arc<dyn TranslationBackend>> {
        self.google
            .clone()
            .map(|backend| backend as Arc<dyn TranslationBackend>)
    }

    fn replace_google(&mut self, backend: Option<Arc<GoogleBackend>>, cx: &mut Context<Self>) {
        if self.google != backend {
            self.google = backend;
            cx.emit(GoogleCredentialsChanged);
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

pub(super) struct GooglePanel {
    credentials: Entity<GoogleSettings>,
    key_input: Entity<SourceInput>,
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

impl Render for GooglePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let color = Colors::for_appearance(cx.window_appearance());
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
            .id("google-settings")
            .flex()
            .flex_col()
            .gap(px(20.))
            .on_action(cx.listener(|view, _: &SaveGoogleKey, window, cx| view.save(window, cx)))
            .child(super::heading(Provider::Google.name()))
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
