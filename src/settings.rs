mod general;
mod google;
mod preferences;

use std::{cell::Cell, rc::Rc, sync::Arc};

use gpui::{
    App, Bounds, Context, Entity, EventEmitter, FocusHandle, FontWeight, KeyBinding, MouseButton,
    Window, WindowBounds, WindowDecorations, WindowHandle, WindowOptions, actions, div, prelude::*,
    px, size,
};

use crate::{
    popup::{Colors, Icon, activate, control, icon_button},
    translation::{Provider, TranslationBackend},
};
use general::GeneralSettings;
use google::{GooglePanel, GoogleSettings, GoogleSettingsChanged};

const SETTINGS_ID: &str = "io.github.harryxu.Altumflow.Settings";

actions!(settings, [CloseSettings, NextControl, PreviousControl]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", CloseSettings, Some("Settings")),
        KeyBinding::new("tab", NextControl, Some("Settings")),
        KeyBinding::new("shift-tab", PreviousControl, Some("Settings")),
    ]);
    google::bind_keys(cx);
}

#[derive(Default)]
struct WindowState {
    opening: Cell<bool>,
    handle: Cell<Option<WindowHandle<SettingsWindow>>>,
}

pub struct ProviderChanged(pub Provider);

impl EventEmitter<ProviderChanged> for AppSettings {}

pub struct AppSettings {
    general: Entity<GeneralSettings>,
    google: Entity<GoogleSettings>,
    window: Rc<WindowState>,
}

impl AppSettings {
    pub fn load(cx: &mut Context<Self>) -> Self {
        let google = cx.new(GoogleSettings::load);
        cx.subscribe(&google, |_, _, _: &GoogleSettingsChanged, cx| {
            cx.emit(ProviderChanged(Provider::Google));
        })
        .detach();
        Self {
            general: cx.new(GeneralSettings::load),
            google,
            window: Rc::default(),
        }
    }

    pub fn provider_enabled(&self, provider: Provider, cx: &App) -> bool {
        match provider {
            Provider::Google => self.google.read(cx).is_enabled(),
        }
    }

    pub fn backend(&self, provider: Provider, cx: &App) -> Option<Arc<dyn TranslationBackend>> {
        match provider {
            Provider::Google => self.google.read(cx).backend(),
        }
    }

    pub fn font_size(&self, cx: &App) -> gpui::Pixels {
        self.general.read(cx).font_size()
    }

    pub fn observe_font_size<V: 'static>(settings: &Entity<Self>, cx: &mut Context<V>) {
        let general = settings.read(cx).general.clone();
        cx.observe(&general, |_, _, cx| cx.notify()).detach();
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
        let bounds = Bounds::centered(None, size(px(640.), px(540.)), cx);
        let window_state = state.clone();
        let open = cx.open_window(
            WindowOptions {
                app_id: Some(SETTINGS_ID.to_owned()),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(480.), px(300.))),
                window_decorations: Some(WindowDecorations::Client),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("Altumflow Settings".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |window, cx| {
                let settings = settings.read(cx);
                let general = settings.general.clone();
                let credentials = settings.google.clone();
                cx.new(|cx| {
                    let google = cx.new(|cx| GooglePanel::new(credentials, window, cx));
                    let focus = std::array::from_fn(|_| cx.focus_handle().tab_stop(true));
                    focus[Section::General as usize].focus(window, cx);
                    SettingsWindow {
                        selected: Section::General,
                        focus,
                        general,
                        google,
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
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    General,
    Google,
}

impl Section {
    fn name(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Google => Provider::Google.name(),
        }
    }
}

struct SettingsWindow {
    selected: Section,
    focus: [FocusHandle; 2],
    general: Entity<GeneralSettings>,
    google: Entity<GooglePanel>,
    window_state: Rc<WindowState>,
}

impl Drop for SettingsWindow {
    fn drop(&mut self) {
        self.window_state.handle.set(None);
    }
}

impl SettingsWindow {
    fn select(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        self.focus[section as usize].focus(window, cx);
        self.selected = section;
        cx.notify();
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let color = Colors::for_appearance(cx.window_appearance());
        let sidebar = div()
            .id("settings-categories")
            .w(px(152.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(10.))
            .bg(color.panel)
            .border_r_1()
            .border_color(color.separator)
            .role(gpui::accesskit::Role::ListBox)
            .aria_label("Settings categories")
            .on_key_down(cx.listener(|view, event: &gpui::KeyDownEvent, window, cx| {
                if matches!(event.keystroke.key.as_str(), "up" | "down") {
                    cx.stop_propagation();
                    let next = match view.selected {
                        Section::General => Section::Google,
                        Section::Google => Section::General,
                    };
                    view.select(next, window, cx);
                }
            }))
            .children([Section::General, Section::Google].map(|section| {
                let selected = self.selected == section;
                let focus = self.focus[section as usize].clone();
                activate(
                    control(
                        ("settings-section", section as usize),
                        section.name(),
                        color,
                    )
                    .track_focus(&focus)
                    .role(gpui::accesskit::Role::ListBoxOption)
                    .aria_selected(selected)
                    .h(px(34.))
                    .flex()
                    .items_center()
                    .when(selected, |row| {
                        row.bg(color.selection)
                            .text_color(color.text)
                            .font_weight(FontWeight::SEMIBOLD)
                    }),
                    cx.listener(move |view, _: &(), window, cx| {
                        view.select(section, window, cx);
                    }),
                )
            }));
        let content = div()
            .id(("settings-page", self.selected as usize))
            .flex_1()
            .min_w(px(0.))
            .overflow_y_scroll()
            .p(px(24.))
            .child(match self.selected {
                Section::General => self.general.clone().into_any_element(),
                Section::Google => self.google.clone().into_any_element(),
            });

        div()
            .id("settings")
            .key_context("Settings")
            .size_full()
            .flex()
            .flex_col()
            .text_size(px(14.))
            .line_height(px(21.))
            .bg(color.base)
            .border_1()
            .border_color(color.separator)
            .text_color(color.text)
            .on_action(|_: &CloseSettings, window, _| window.remove_window())
            .on_action(|_: &NextControl, window, cx| window.focus_next(cx))
            .on_action(|_: &PreviousControl, window, cx| window.focus_prev(cx))
            .child(
                div()
                    .h(px(36.))
                    .flex_none()
                    .px(px(13.))
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(color.separator)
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
                    .flex()
                    .flex_1()
                    .min_h(px(0.))
                    .child(sidebar)
                    .child(content),
            )
    }
}

fn heading(label: &'static str) -> impl IntoElement {
    div()
        .text_size(px(22.))
        .line_height(px(29.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(label)
}
