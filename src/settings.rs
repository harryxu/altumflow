mod bing;
mod general;
mod google;
pub(crate) mod preferences;

use std::{cell::Cell, rc::Rc, sync::Arc};

use gpui::{
    AnyWindowHandle, App, Bounds, Context, Entity, EventEmitter, FocusHandle, FontWeight,
    KeyBinding, Task, Window, WindowBounds, WindowDecorations, WindowOptions, actions,
    component::{
        IconName, Sizable, TitleBar,
        button::{Button, ButtonVariants},
        label::Label,
        scroll::ScrollableElement,
        sidebar::{Sidebar, SidebarCollapsible, SidebarMenu, SidebarMenuItem},
        switch::Switch,
    },
    div,
    prelude::*,
    px, size,
};

use crate::{
    translation::{Provider, TranslationBackend},
    ui::{follow_system_appearance, window_title},
};
use bing::BingSettings;
use general::GeneralSettings;
use google::{GooglePanel, GoogleSettings, GoogleSettingsChanged};
use preferences::ConfigFile;

const SETTINGS_ID: &str = "io.github.harryxu.Altumflow.Settings";

actions!(settings, [CloseSettings, NextControl, PreviousControl]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", CloseSettings, Some("Settings")),
        KeyBinding::new("tab", NextControl, Some("Settings")),
        KeyBinding::new("shift-tab", PreviousControl, Some("Settings")),
    ]);
}

#[derive(Default)]
struct WindowState {
    opening: Cell<bool>,
    handle: Cell<Option<AnyWindowHandle>>,
}

pub struct ProviderChanged(pub Provider);

impl EventEmitter<ProviderChanged> for AppSettings {}

pub struct AppSettings {
    general: Entity<GeneralSettings>,
    google: Entity<GoogleSettings>,
    bing: Entity<BingSettings>,
    window: Rc<WindowState>,
}

impl AppSettings {
    pub fn load(cx: &mut Context<Self>) -> Self {
        Self::with_config(ConfigFile::new(), cx)
    }

    fn with_config(config: ConfigFile, cx: &mut Context<Self>) -> Self {
        let google = cx.new(|cx| GoogleSettings::load(config.clone(), cx));
        cx.subscribe(&google, |_, _, _: &GoogleSettingsChanged, cx| {
            cx.emit(ProviderChanged(Provider::Google));
        })
        .detach();
        let bing = cx.new(|_| BingSettings::load(config.clone()));
        cx.subscribe(&bing, |_, _, event: &ProviderChanged, cx| {
            cx.emit(ProviderChanged(event.0));
        })
        .detach();
        Self {
            bing,
            general: cx.new(|_| GeneralSettings::load(config)),
            google,
            window: Rc::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn for_test(backend: Arc<dyn TranslationBackend>, cx: &mut Context<Self>) -> Self {
        let settings = Self::with_config(ConfigFile::default(), cx);
        settings
            .bing
            .update(cx, |bing, _| bing.use_test_backend(backend));
        settings
    }

    pub fn provider_enabled(&self, provider: Provider, cx: &App) -> bool {
        match provider {
            Provider::Google => self.google.read(cx).is_enabled(),
            Provider::Bing => self.bing.read(cx).is_enabled(),
        }
    }

    pub fn backend(&self, provider: Provider, cx: &App) -> Option<Arc<dyn TranslationBackend>> {
        match provider {
            Provider::Google => self.google.read(cx).backend(),
            Provider::Bing => self.bing.read(cx).backend(),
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

    pub fn open(settings: Entity<Self>, cx: &mut App) -> Task<bool> {
        let state = settings.read(cx).window.clone();
        if state.opening.get() {
            return Task::ready(false);
        }
        if let Some(handle) = state.handle.get()
            && handle
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        {
            return Task::ready(true);
        }
        state.opening.set(true);
        let bounds = Bounds::centered(None, size(px(680.), px(540.)), cx);
        let window_state = state.clone();
        let open = gpui::open_window(
            WindowOptions {
                app_id: Some(SETTINGS_ID.to_owned()),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(480.), px(300.))),
                window_decorations: Some(WindowDecorations::Client),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("Altumflow Settings".into()),
                    ..TitleBar::title_bar_options()
                }),
                ..TitleBar::window_options()
            },
            cx,
            move |window, cx| {
                let settings = settings.read(cx);
                let general = settings.general.clone();
                let credentials = settings.google.clone();
                let bing = settings.bing.clone();
                cx.new(|cx| {
                    follow_system_appearance(window, cx);
                    let google = cx.new(|cx| GooglePanel::new(credentials.clone(), window, cx));
                    cx.observe(&credentials, |_, _, cx| cx.notify()).detach();
                    cx.observe(&bing, |_, _, cx| cx.notify()).detach();
                    let focus_handle = cx.focus_handle();
                    focus_handle.focus(window, cx);
                    SettingsWindow {
                        selected: Section::General,
                        focus_handle,
                        general,
                        google_settings: credentials,
                        google,
                        bing,
                        window_state,
                    }
                })
            },
        );
        cx.spawn(async move |_| {
            let result = open.await;
            state.opening.set(false);
            match result {
                Ok((handle, _)) => {
                    state.handle.set(Some(handle));
                    true
                }
                Err(error) => {
                    eprintln!("Could not open Altumflow Settings. {error}");
                    false
                }
            }
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    General,
    Provider(Provider),
}

impl Section {
    fn id(self) -> usize {
        match self {
            Self::General => 0,
            Self::Provider(provider) => 1 + provider.index(),
        }
    }
}

struct SettingsWindow {
    selected: Section,
    focus_handle: FocusHandle,
    general: Entity<GeneralSettings>,
    google_settings: Entity<GoogleSettings>,
    google: Entity<GooglePanel>,
    bing: Entity<BingSettings>,
    window_state: Rc<WindowState>,
}

impl Drop for SettingsWindow {
    fn drop(&mut self) {
        self.window_state.handle.set(None);
    }
}

impl SettingsWindow {
    fn select(&mut self, section: Section, cx: &mut Context<Self>) {
        self.selected = section;
        cx.notify();
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sidebar = Sidebar::new("settings-sidebar")
            .collapsible(SidebarCollapsible::None)
            .w(px(240.))
            .child(
                SidebarMenu::new()
                    .child(
                        SidebarMenuItem::new("General")
                            .id("general")
                            .icon(IconName::Settings)
                            .active(self.selected == Section::General)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.select(Section::General, cx);
                            })),
                    )
                    .child(
                        SidebarMenuItem::new("Translation Providers")
                            .id("translation-providers")
                            .icon(IconName::Globe)
                            .default_open(true)
                            .click_to_toggle(true)
                            .children(Provider::ALL.map(|provider| {
                                let enabled = match provider {
                                    Provider::Google => self.google_settings.read(cx).is_enabled(),
                                    Provider::Bing => self.bing.read(cx).is_enabled(),
                                };
                                let google_settings = self.google_settings.clone();
                                let bing = self.bing.clone();
                                SidebarMenuItem::new(provider.name())
                                    .id(("provider", provider.index()))
                                    .active(self.selected == Section::Provider(provider))
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.select(Section::Provider(provider), cx);
                                    }))
                                    .suffix(move |_, _| {
                                        let google_settings = google_settings.clone();
                                        let bing = bing.clone();
                                        Switch::new(("provider-enabled", provider.index()))
                                            .small()
                                            .checked(enabled)
                                            .accessibility_label(format!(
                                                "Enable {}",
                                                provider.name()
                                            ))
                                            .on_change(move |enabled, _, cx| {
                                                cx.stop_propagation();
                                                match provider {
                                                    Provider::Google => {
                                                        google_settings.update(
                                                            cx,
                                                            |settings, cx| {
                                                                settings.set_enabled(*enabled, cx);
                                                            },
                                                        );
                                                    }
                                                    Provider::Bing => {
                                                        bing.update(cx, |settings, cx| {
                                                            settings.set_enabled(*enabled, cx);
                                                        });
                                                    }
                                                }
                                            })
                                    })
                            })),
                    ),
            );
        let content = div()
            .id(("settings-page", self.selected.id()))
            .flex_1()
            .min_w(px(0.))
            .p(px(24.))
            .child(match self.selected {
                Section::General => self.general.clone().into_any_element(),
                Section::Provider(Provider::Google) => self.google.clone().into_any_element(),
                Section::Provider(Provider::Bing) => self.bing.clone().into_any_element(),
            })
            .overflow_y_scrollbar();

        div()
            .id("settings")
            .key_context("Settings")
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .text_size(px(14.))
            .line_height(px(21.))
            .on_action(|_: &CloseSettings, window, _| window.remove_window())
            .on_action(|_: &NextControl, window, cx| window.focus_next(cx))
            .on_action(|_: &PreviousControl, window, cx| window.focus_prev(cx))
            .child(
                TitleBar::new()
                    .window_controls(false)
                    .h(px(36.))
                    .pr(px(13.))
                    .child(window_title("Settings"))
                    .child(
                        Button::new("close-settings")
                            .icon(IconName::Close)
                            .ghost()
                            .small()
                            .accessibility_label("Close settings")
                            .tooltip("Close settings")
                            .on_click(|_, window, _| window.remove_window()),
                    ),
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
    Label::new(label)
        .text_size(px(22.))
        .line_height(px(29.))
        .font_weight(FontWeight::SEMIBOLD)
}
