mod bing;
mod ecdict;
mod general;
mod google;
pub(crate) mod preferences;

use std::{cell::Cell, rc::Rc, sync::Arc};

use gpui::{
    AnyWindowHandle, App, Bounds, Context, Entity, EventEmitter, FocusHandle, FontWeight,
    KeyBinding, Task, Window, WindowBounds, WindowDecorations, WindowOptions, actions,
    component::{
        ActiveTheme, Icon, IconName, Sizable, TitleBar,
        button::{Button, ButtonVariants},
        empty::{Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle},
        h_resizable,
        input::{Escape, Input, InputEvent, InputState},
        label::Label,
        resizable_panel,
        scroll::ScrollableElement,
        sidebar::{Sidebar, SidebarCollapsible, SidebarMenu, SidebarMenuItem},
        switch::Switch,
    },
    div,
    prelude::*,
    px, relative, size,
};

use crate::{
    translation::{Provider, TranslationBackend},
    ui::{follow_system_appearance, provider_title, window_title},
};
use bing::BingSettings;
use ecdict::EcdictSettings;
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
    ecdict: Entity<EcdictSettings>,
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
        let ecdict = cx.new(|_| EcdictSettings::load(config.clone()));
        cx.subscribe(&ecdict, |_, _, event: &ProviderChanged, cx| {
            cx.emit(ProviderChanged(event.0));
        })
        .detach();
        Self {
            bing,
            ecdict,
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
            Provider::Ecdict => self.ecdict.read(cx).is_enabled(),
        }
    }

    pub fn backend(&self, provider: Provider, cx: &App) -> Option<Arc<dyn TranslationBackend>> {
        match provider {
            Provider::Google => self.google.read(cx).backend(),
            Provider::Bing => self.bing.read(cx).backend(),
            Provider::Ecdict => self.ecdict.read(cx).backend(),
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
        Self::open_section(settings, Section::General, cx)
    }

    pub fn open_provider(settings: Entity<Self>, provider: Provider, cx: &mut App) -> Task<bool> {
        Self::open_section(settings, Section::Provider(provider), cx)
    }

    fn open_section(settings: Entity<Self>, section: Section, cx: &mut App) -> Task<bool> {
        let state = settings.read(cx).window.clone();
        if state.opening.get() {
            return Task::ready(false);
        }
        if let Some(handle) = state.handle.get()
            && handle
                .update(cx, |view, window, cx| {
                    if let Ok(settings_window) = view.downcast::<SettingsWindow>() {
                        settings_window.update(cx, |settings_window, cx| {
                            settings_window.select(section, cx);
                        });
                    }
                    window.activate_window();
                })
                .is_ok()
        {
            return Task::ready(true);
        }
        state.opening.set(true);
        let open = Self::open_window(settings, state.clone(), section, cx);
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

    fn open_window(
        settings: Entity<Self>,
        window_state: Rc<WindowState>,
        initial_section: Section,
        cx: &mut App,
    ) -> Task<anyhow::Result<(AnyWindowHandle, Entity<SettingsWindow>)>> {
        let bounds = Bounds::centered(None, size(px(680.), px(540.)), cx);
        gpui::open_window(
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
                let ecdict = settings.ecdict.clone();
                cx.new(|cx| {
                    follow_system_appearance(window, cx);
                    let google = cx.new(|cx| GooglePanel::new(credentials.clone(), window, cx));
                    let search_input = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("Search settings...")
                            .default_value("")
                    });
                    cx.subscribe(&search_input, |_, _, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change) {
                            cx.notify();
                        }
                    })
                    .detach();
                    cx.observe(&general, |_, _, cx| cx.notify()).detach();
                    cx.observe(&credentials, |_, _, cx| cx.notify()).detach();
                    cx.observe(&google, |_, _, cx| cx.notify()).detach();
                    cx.observe(&bing, |_, _, cx| cx.notify()).detach();
                    cx.observe(&ecdict, |_, _, cx| cx.notify()).detach();
                    let focus_handle = cx.focus_handle();
                    focus_handle.focus(window, cx);
                    SettingsWindow {
                        selected: initial_section,
                        search_input,
                        focus_handle,
                        general,
                        google_settings: credentials,
                        google,
                        bing,
                        ecdict,
                        window_state,
                    }
                })
            },
        )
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

    fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Provider(provider) => provider.name(),
        }
    }
}

struct SettingsWindow {
    selected: Section,
    search_input: Entity<InputState>,
    focus_handle: FocusHandle,
    general: Entity<GeneralSettings>,
    google_settings: Entity<GoogleSettings>,
    google: Entity<GooglePanel>,
    bing: Entity<BingSettings>,
    ecdict: Entity<EcdictSettings>,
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

    fn provider_matches(&self, provider: Provider, query: &str, cx: &App) -> bool {
        match provider {
            Provider::Google => GooglePanel::has_match(&self.google, query, cx),
            Provider::Bing => BingSettings::has_match(query),
            Provider::Ecdict => EcdictSettings::has_match(query),
        }
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.search_input.read(cx).value();
        let general_matches = GeneralSettings::has_match(&query);
        let matching_providers: Vec<Provider> = Provider::ALL
            .into_iter()
            .filter(|&provider| self.provider_matches(provider, &query, cx))
            .collect();

        let is_visible = |section: Section| match section {
            Section::General => general_matches,
            Section::Provider(provider) => matching_providers.contains(&provider),
        };
        let effective_selected = if is_visible(self.selected) {
            Some(self.selected)
        } else if general_matches {
            Some(Section::General)
        } else {
            matching_providers.first().copied().map(Section::Provider)
        };

        let search_header = div()
            .w_full()
            .on_action({
                let search_input = self.search_input.clone();
                move |_: &Escape, window, cx| {
                    if search_input.read(cx).value().is_empty() {
                        cx.propagate();
                        return;
                    }
                    search_input.update(cx, |input, cx| input.clean(window, cx));
                }
            })
            .child(
                Input::new(&self.search_input)
                    .prefix(IconName::Search)
                    .cleanable(true)
                    .aria_label("Search settings"),
            );

        let mut sidebar_menu = SidebarMenu::new();
        if general_matches {
            sidebar_menu = sidebar_menu.child(
                SidebarMenuItem::new("General")
                    .id("general")
                    .icon(IconName::Settings)
                    .active(effective_selected == Some(Section::General))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.select(Section::General, cx);
                    })),
            );
        }
        if !matching_providers.is_empty() {
            sidebar_menu = sidebar_menu.child(
                SidebarMenuItem::new("Translation Providers")
                    .id("translation-providers")
                    .icon(IconName::Globe)
                    .default_open(true)
                    .click_to_toggle(true)
                    .children(matching_providers.iter().copied().map(|provider| {
                        let enabled = match provider {
                            Provider::Google => self.google_settings.read(cx).is_enabled(),
                            Provider::Bing => self.bing.read(cx).is_enabled(),
                            Provider::Ecdict => self.ecdict.read(cx).is_enabled(),
                        };
                        let google_settings = self.google_settings.clone();
                        let bing = self.bing.clone();
                        let ecdict = self.ecdict.clone();
                        SidebarMenuItem::new(provider.name())
                            .id(("provider", provider.index()))
                            .active(effective_selected == Some(Section::Provider(provider)))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.select(Section::Provider(provider), cx);
                            }))
                            .suffix(move |_, _| {
                                let google_settings = google_settings.clone();
                                let bing = bing.clone();
                                let ecdict = ecdict.clone();
                                Switch::new(("provider-enabled", provider.index()))
                                    .small()
                                    .checked(enabled)
                                    .accessibility_label(format!("Enable {}", provider.name()))
                                    .on_change(move |enabled, _, cx| {
                                        cx.stop_propagation();
                                        match provider {
                                            Provider::Google => {
                                                google_settings.update(cx, |settings, cx| {
                                                    settings.set_enabled(*enabled, cx);
                                                });
                                            }
                                            Provider::Bing => {
                                                bing.update(cx, |settings, cx| {
                                                    settings.set_enabled(*enabled, cx);
                                                });
                                            }
                                            Provider::Ecdict => {
                                                ecdict.update(cx, |settings, cx| {
                                                    settings.set_enabled(*enabled, cx);
                                                });
                                            }
                                        }
                                    })
                            })
                    })),
            );
        }

        let sidebar = Sidebar::new("settings-sidebar")
            .w(relative(1.))
            .border_0()
            .collapsible(SidebarCollapsible::None)
            .header(search_header)
            .child(sidebar_menu);

        let content = match effective_selected {
            Some(section) => div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .px(px(24.))
                        .py(px(16.))
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(match section {
                            Section::General => heading(section.title()).into_any_element(),
                            Section::Provider(provider) => {
                                provider_title(provider, px(24.), heading(section.title()))
                                    .into_any_element()
                            }
                        }),
                )
                .child(
                    div()
                        .id(("settings-page", section.id()))
                        .flex_1()
                        .min_h(px(0.))
                        .min_w(px(0.))
                        .p(px(24.))
                        .child(match section {
                            Section::General => {
                                GeneralSettings::render_panel(&self.general, &query, cx)
                                    .into_any_element()
                            }
                            Section::Provider(Provider::Google) => {
                                GooglePanel::render_panel(&self.google, &query, cx)
                                    .into_any_element()
                            }
                            Section::Provider(Provider::Bing) => {
                                BingSettings::render_panel(&self.bing, &query, cx)
                                    .into_any_element()
                            }
                            Section::Provider(Provider::Ecdict) => {
                                EcdictSettings::render_panel(&self.ecdict, &query, cx)
                                    .into_any_element()
                            }
                        })
                        .overflow_y_scrollbar(),
                )
                .into_any_element(),
            None => div()
                .id("settings-no-results")
                .size_full()
                .child(render_no_results())
                .into_any_element(),
        };

        div()
            .id("settings")
            .key_context("Settings")
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_col()
            .text_size(px(14.))
            .line_height(px(21.))
            .on_action(cx.listener(|view, _: &CloseSettings, window, cx| {
                if !view.search_input.read(cx).value().is_empty() {
                    view.search_input
                        .update(cx, |input, cx| input.clean(window, cx));
                    return;
                }
                window.remove_window();
            }))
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
                div().flex_1().min_h(px(0.)).w_full().child(
                    h_resizable("settings-layout")
                        .child(
                            resizable_panel()
                                .size(px(240.))
                                .size_range(px(180.)..px(360.))
                                .child(sidebar),
                        )
                        .child(resizable_panel().child(content)),
                ),
            )
    }
}

pub(super) fn matches_query(query: &str, haystacks: &[&str]) -> bool {
    let query = query.trim();
    if query.is_empty() {
        return true;
    }
    let query = query.to_lowercase();
    haystacks
        .iter()
        .any(|text| text.to_lowercase().contains(&query))
}

fn render_no_results() -> impl IntoElement {
    Empty::new().size_full().header(
        EmptyHeader::new()
            .media(
                EmptyMedia::new()
                    .with_variant(EmptyMediaVariant::Icon)
                    .child(Icon::new(IconName::Search)),
            )
            .title(EmptyTitle::new().child("No matching settings"))
            .description(EmptyDescription::new().child("Try a different search term.")),
    )
}

fn heading(label: &'static str) -> impl IntoElement {
    Label::new(label)
        .text_size(px(22.))
        .line_height(px(29.))
        .font_weight(FontWeight::SEMIBOLD)
}

#[cfg(test)]
mod tests;
