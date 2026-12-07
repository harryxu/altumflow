use std::{cell::Cell, rc::Rc, sync::Arc};

use gpui::{
    App, Bounds, Context, Entity, EventEmitter, FontWeight, KeyBinding, MouseButton, Window,
    WindowBounds, WindowDecorations, WindowHandle, WindowOptions, actions, div, prelude::*, px,
    size,
};

use crate::{
    popup::{Colors, Icon, activate, control, icon_button},
    source_input::SourceInput,
    translation::{Provider, TranslationBackend, google::GoogleBackend},
};

const SETTINGS_ID: &str = "io.github.harryxu.Altumflow.Settings";
const GOOGLE_CREDENTIAL: &str = "io.github.harryxu.Altumflow/google-cloud-translation";

actions!(
    settings,
    [CloseSettings, SaveGoogleKey, NextControl, PreviousControl]
);

#[derive(Default)]
struct SettingsWindow {
    opening: Cell<bool>,
    handle: Cell<Option<WindowHandle<Settings>>>,
}

pub struct ProviderChanged(pub Provider);

impl EventEmitter<ProviderChanged> for ProviderSettings {}

pub struct ProviderSettings {
    google: Option<Arc<GoogleBackend>>,
    key_is_persistent: bool,
    busy: bool,
    status: Option<&'static str>,
    window: Rc<SettingsWindow>,
}

impl ProviderSettings {
    pub fn load(cx: &mut Context<Self>) -> Self {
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
            window: Rc::default(),
        }
    }

    pub fn backend(&self, provider: Provider) -> Option<Arc<dyn TranslationBackend>> {
        match provider {
            Provider::Google => self
                .google
                .clone()
                .map(|backend| backend as Arc<dyn TranslationBackend>),
        }
    }

    pub fn window_is_open(&self) -> bool {
        self.window.opening.get() || self.window.handle.get().is_some()
    }

    pub fn open(settings: Entity<Self>, cx: &mut App) {
        let state = settings.read(cx).window.clone();
        if state.opening.get() {
            return;
        }
        if let Some(handle) = state.handle.get()
            && handle
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        {
            return;
        }
        state.opening.set(true);
        let bounds = Bounds::centered(None, size(px(450.), px(250.)), cx);
        let window_state = state.clone();
        let open = cx.open_window(
            WindowOptions {
                app_id: Some(SETTINGS_ID.to_owned()),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(360.), px(220.))),
                window_decorations: Some(WindowDecorations::Client),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("Altumflow Settings".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    let color = Colors::for_appearance(window.appearance());
                    let key_input = cx.new(|cx| {
                        let mut input = SourceInput::secret(
                            "Google Cloud API key",
                            "Enter Google Cloud API key",
                            cx,
                        );
                        input.set_colors(color.muted, color.accent, color.selection);
                        input
                    });
                    cx.observe_window_appearance(window, |view: &mut Settings, window, cx| {
                        let color = Colors::for_appearance(window.appearance());
                        view.key_input.update(cx, |input, cx| {
                            input.set_colors(color.muted, color.accent, color.selection);
                            cx.notify();
                        });
                    })
                    .detach();
                    key_input.read(cx).focus.clone().focus(window, cx);
                    cx.observe(&settings, |_, _, cx| cx.notify()).detach();
                    Settings {
                        settings,
                        key_input,
                        window_state,
                    }
                })
            },
        );
        cx.spawn(async move |_| {
            if let Ok(handle) = open.await {
                state.handle.set(Some(handle));
            } else {
                eprintln!("Could not open Altumflow Settings.");
            }
            state.opening.set(false);
        })
        .detach();
    }

    fn replace_google(&mut self, backend: Option<Arc<GoogleBackend>>, cx: &mut Context<Self>) {
        if self.google != backend {
            self.google = backend;
            cx.emit(ProviderChanged(Provider::Google));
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

struct Settings {
    settings: Entity<ProviderSettings>,
    key_input: Entity<SourceInput>,
    window_state: Rc<SettingsWindow>,
}

impl Drop for Settings {
    fn drop(&mut self) {
        self.window_state.handle.set(None);
    }
}

impl Settings {
    pub fn bind_keys(cx: &mut App) {
        cx.bind_keys([
            KeyBinding::new("escape", CloseSettings, Some("ProviderSettings")),
            KeyBinding::new("enter", SaveGoogleKey, Some("SecretInput")),
            KeyBinding::new("tab", NextControl, Some("ProviderSettings")),
            KeyBinding::new("shift-tab", PreviousControl, Some("ProviderSettings")),
        ]);
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.key_input.read(cx);
        if input.is_composing() || self.settings.read(cx).busy {
            return;
        }
        let key = input.text.trim().to_owned();
        if self
            .settings
            .update(cx, |settings, cx| settings.save(key, cx))
        {
            self.key_input
                .update(cx, |input, cx| input.reset(String::new(), window, cx));
        }
    }
}

pub fn bind_keys(cx: &mut App) {
    Settings::bind_keys(cx);
}

impl Render for Settings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let color = Colors::for_appearance(cx.window_appearance());
        let settings = self.settings.read(cx);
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
            .id("provider-settings")
            .key_context("ProviderSettings")
            .size_full()
            .flex()
            .flex_col()
            .bg(color.base)
            .border_1()
            .border_color(color.separator)
            .text_color(color.text)
            .on_action(|_: &CloseSettings, window, _| window.remove_window())
            .on_action(
                cx.listener(|settings, _: &SaveGoogleKey, window, cx| settings.save(window, cx)),
            )
            .on_action(|_: &NextControl, window, cx| window.focus_next(cx))
            .on_action(|_: &PreviousControl, window, cx| window.focus_prev(cx))
            .child(
                div()
                    .h(px(36.))
                    .px(px(13.))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .h_full()
                            .flex_1()
                            .flex()
                            .items_center()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.start_window_move()
                            })
                            .child("Settings"),
                    )
                    .child(icon_button(
                        "close-settings",
                        "Close settings",
                        Icon::Close,
                        color,
                        |_, window, _| window.remove_window(),
                    )),
            )
            .child(
                div()
                    .p(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(9.))
                    .child(
                        div()
                            .text_size(px(19.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Translation providers"),
                    )
                    .child(div().text_size(px(15.)).child(Provider::Google.name()))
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
                                        view.settings.update(cx, ProviderSettings::remove)
                                    }),
                                ))
                            }),
                    ),
            )
    }
}
