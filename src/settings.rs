mod about;
mod general;
pub(crate) mod preferences;
mod speech;

use std::{cell::Cell, collections::HashMap, rc::Rc, sync::Arc};

use altumflow::speech::settings::SpeechSettings;
use gpui::{
    AnyElement, AnyWindowHandle, App, Bounds, Context, Entity, EventEmitter, FocusHandle,
    FontWeight, KeyBinding, Task, Window, WindowBounds, WindowDecorations, WindowOptions, actions,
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
    desktop::{
        self, AutostartHost, PopupMode,
        shortcut::{GlobalShortcut, GlobalShortcutAction, GlobalShortcutHost},
    },
    translation::{ProviderId, TranslationBackend, TranslationProvider},
    ui::{provider_title, sync_window_theme, window_title},
};
pub use general::ThemePreference;
use general::GeneralSettings;
use preferences::ConfigFile;
pub(crate) use speech::SpeechChanged;
use speech::SpeechPreferences;

const SETTINGS_ID: &str = "io.github.harryxu.Altumflow.Settings";

actions!(
    settings,
    [CloseSettings, CloseSettingsWindow, NextControl, PreviousControl]
);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", CloseSettings, Some("Settings")),
        KeyBinding::new("tab", NextControl, Some("Settings")),
        KeyBinding::new("shift-tab", PreviousControl, Some("Settings")),
    ]);
    #[cfg(target_os = "macos")]
    cx.bind_keys([KeyBinding::new("cmd-w", CloseSettingsWindow, Some("Settings"))]);
}

#[derive(Default)]
struct WindowState {
    opening: Cell<bool>,
    handle: Cell<Option<AnyWindowHandle>>,
}

#[derive(Clone, Copy)]
pub struct ProviderChanged(pub ProviderId);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderPlacement {
    Before,
    After,
}

impl EventEmitter<ProviderChanged> for AppSettings {}

/// Settings and lifecycle seam for a single translation provider.
///
/// Implement this in `src/translation/providers/<provider>/settings.rs` and register the adapter in
/// `translation::providers::builtins`.
/// - Reuse [`preferences::ProviderToggle`] for `translators.<id>.enabled` persistence.
/// - Return `None` from [`backend`](Self::backend) when disabled, and
///   `Some(Arc::new(UnconfiguredBackend(...)))` when enabled but missing prerequisites
///   so the translation popup offers a Settings link (ADR 0006).
/// - Forward provider state changes as [`ProviderChanged`] via
///   [`subscribe_changes`](Self::subscribe_changes) so open popups re-translate.
pub(crate) trait ProviderSettings {
    fn provider(&self) -> &dyn TranslationProvider;

    fn is_enabled(&self, cx: &App) -> bool;

    fn set_enabled(&self, enabled: bool, cx: &mut App);

    fn backend(&self, cx: &App) -> Option<Arc<dyn TranslationBackend>>;

    fn subscribe_changes(&self, cx: &mut Context<AppSettings>);

    fn open_panel(
        &self,
        window: &mut Window,
        cx: &mut Context<SettingsWindow>,
    ) -> Box<dyn ProviderPanel>;
}

/// Window-scoped settings panel created by [`ProviderSettings::open_panel`].
pub(crate) trait ProviderPanel {
    fn has_match(&self, query: &str, cx: &App) -> bool;

    fn render(&self, query: &str, cx: &App) -> AnyElement;
}

pub struct AppSettings {
    pub updates: Entity<crate::update::Updates>,
    config: ConfigFile,
    general: Entity<GeneralSettings>,
    speech: SpeechPreferences,
    providers: Vec<Rc<dyn ProviderSettings>>,
    expanded_providers: HashMap<ProviderId, bool>,
    popup_mode: PopupMode,
    unpinned_mode: PopupMode,
    window: Rc<WindowState>,
}

impl AppSettings {
    pub fn load(cx: &mut Context<Self>) -> Self {
        Self::with_config(ConfigFile::new(), cx)
    }

    fn with_config(config: ConfigFile, cx: &mut Context<Self>) -> Self {
        let providers = crate::translation::providers::builtins(&config, cx);
        Self::with_providers(config, providers, cx)
    }

    pub(crate) fn with_providers(
        config: ConfigFile,
        providers: Vec<Rc<dyn ProviderSettings>>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_providers_and_shortcut_host(
            config,
            providers,
            desktop::system_shortcut_host(),
            cx,
        )
    }

    pub(crate) fn with_providers_and_shortcut_host(
        config: ConfigFile,
        providers: Vec<Rc<dyn ProviderSettings>>,
        shortcut_host: Arc<dyn GlobalShortcutHost>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_providers_and_hosts(
            config,
            providers,
            shortcut_host,
            desktop::system_autostart_host(),
            cx,
        )
    }

    pub(crate) fn with_providers_and_hosts(
        config: ConfigFile,
        providers: Vec<Rc<dyn ProviderSettings>>,
        shortcut_host: Arc<dyn GlobalShortcutHost>,
        autostart_host: Arc<dyn AutostartHost>,
        cx: &mut Context<Self>,
    ) -> Self {
        let providers = apply_saved_order(&config, providers);
        let saved = config.load();
        let mut expanded_providers = HashMap::new();
        for entry in &providers {
            let id = entry.provider().id();
            if let Some(value) = saved["translators"][id.as_str()]["expanded"].as_bool() {
                expanded_providers.insert(id, value);
            }
        }
        let popup = &saved["popup"];
        let popup_mode = match popup["mode"].as_str() {
            Some("window") => PopupMode::Window,
            Some("always_on_top") => PopupMode::AlwaysOnTop,
            None if popup["pinned"].as_bool() == Some(true) => PopupMode::AlwaysOnTop,
            _ => PopupMode::Popup,
        };
        let unpinned_mode = if popup_mode == PopupMode::Window
            || (popup_mode.is_pinned() && popup["return_mode"] == "window")
        {
            PopupMode::Window
        } else {
            PopupMode::Popup
        };
        for provider in &providers {
            provider.subscribe_changes(cx);
        }
        Self {
            updates: cx.new(|_| crate::update::Updates::new(config.clone(), &saved)),
            general: cx.new(|cx| {
                GeneralSettings::load(config.clone(), shortcut_host, autostart_host, cx)
            }),
            speech: SpeechPreferences::load(config.clone(), &saved),
            config,
            providers,
            expanded_providers,
            popup_mode,
            unpinned_mode,
            window: Rc::default(),
        }
    }

    #[cfg(test)]
    pub(super) fn launch_at_login(&self, cx: &App) -> bool {
        self.general.read(cx).launch_at_login()
    }

    #[cfg(test)]
    pub(super) fn autostart_error<'a>(&self, cx: &'a App) -> Option<&'a str> {
        self.general.read(cx).autostart_error()
    }

    pub fn global_shortcuts(&self, cx: &App) -> [(GlobalShortcutAction, Option<GlobalShortcut>); 2] {
        self.general.read(cx).global_shortcuts()
    }

    #[cfg(test)]
    pub(super) fn shortcut(&self, action: GlobalShortcutAction, cx: &App) -> Option<GlobalShortcut> {
        self.general.read(cx).shortcut(action)
    }

    #[cfg(test)]
    pub(super) fn shortcut_error<'a>(&self, cx: &'a App) -> Option<&'a str> {
        self.general.read(cx).shortcut_error()
    }

    pub fn popup_mode(&self) -> PopupMode {
        self.popup_mode
    }

    pub fn pin_target(&self) -> PopupMode {
        if self.popup_mode.is_pinned() {
            self.unpinned_mode
        } else {
            PopupMode::AlwaysOnTop
        }
    }

    pub fn set_popup_mode(
        &mut self,
        mode: PopupMode,
        cx: &mut Context<Self>,
    ) -> std::io::Result<()> {
        self.popup_mode = mode;
        if !mode.is_pinned() {
            self.unpinned_mode = mode;
        }
        cx.notify();
        let key = |mode| match mode {
            PopupMode::Popup => "popup",
            PopupMode::Window => "window",
            PopupMode::AlwaysOnTop => "always_on_top",
        };
        self.config.save_section(
            &["popup"],
            serde_json::json!({
                "mode": key(mode),
                "return_mode": key(self.unpinned_mode),
            }),
        )
    }

    pub fn provider_expanded(&self, provider: ProviderId) -> bool {
        self.expanded_providers
            .get(&provider)
            .copied()
            .unwrap_or(true)
    }

    pub fn set_provider_expanded(
        &mut self,
        provider: ProviderId,
        expanded: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.provider_expanded(provider) == expanded {
            return false;
        }
        self.expanded_providers.insert(provider, expanded);
        if let Err(error) = self.config.save_section(
            &["translators", provider.as_str()],
            serde_json::json!({ "expanded": expanded }),
        ) {
            eprintln!("Could not save the translation provider panel state: {error}");
        }
        cx.notify();
        true
    }

    pub fn provider_ids(&self) -> Vec<ProviderId> {
        self.providers
            .iter()
            .map(|entry| entry.provider().id())
            .collect()
    }

    pub fn move_provider(
        &mut self,
        provider: ProviderId,
        target: ProviderId,
        placement: ProviderPlacement,
        cx: &mut Context<Self>,
    ) -> bool {
        if provider == target {
            return false;
        }
        let Some(from_ix) = self
            .providers
            .iter()
            .position(|entry| entry.provider().id() == provider)
        else {
            return false;
        };
        if !self
            .providers
            .iter()
            .any(|entry| entry.provider().id() == target)
        {
            return false;
        }

        let moved = self.providers.remove(from_ix);
        let target_ix = self
            .providers
            .iter()
            .position(|entry| entry.provider().id() == target)
            .expect("target provider checked above");
        let insert_ix = match placement {
            ProviderPlacement::Before => target_ix,
            ProviderPlacement::After => target_ix + 1,
        };
        self.providers.insert(insert_ix, moved);
        if insert_ix == from_ix {
            return false;
        }

        let order: Vec<&str> = self
            .providers
            .iter()
            .map(|entry| entry.provider().id().as_str())
            .collect();
        if let Err(error) = self
            .config
            .save_section(&[], serde_json::json!({ "translator_order": order }))
        {
            eprintln!("Could not save translation provider order: {error}");
        }
        cx.notify();
        true
    }

    pub fn provider(&self, id: ProviderId) -> Option<&dyn TranslationProvider> {
        self.find_provider(id).map(|entry| entry.provider())
    }

    pub fn provider_enabled(&self, id: ProviderId, cx: &App) -> bool {
        self.find_provider(id)
            .is_some_and(|entry| entry.is_enabled(cx))
    }

    pub fn backend(&self, id: ProviderId, cx: &App) -> Option<Arc<dyn TranslationBackend>> {
        self.find_provider(id).and_then(|entry| entry.backend(cx))
    }

    fn find_provider(&self, id: ProviderId) -> Option<&Rc<dyn ProviderSettings>> {
        self.providers
            .iter()
            .find(|entry| entry.provider().id() == id)
    }

    pub fn show_tray_icon(&self, cx: &App) -> bool {
        self.general.read(cx).show_tray_icon()
    }

    pub fn theme(&self, cx: &App) -> ThemePreference {
        self.general.read(cx).theme()
    }

    pub fn font_size(&self, cx: &App) -> gpui::Pixels {
        self.general.read(cx).font_size()
    }

    #[cfg(test)]
    pub(super) fn font_size_slider_id(&self, cx: &App) -> gpui::EntityId {
        self.general.read(cx).font_size_slider_id()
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

    pub fn open_about(settings: Entity<Self>, cx: &mut App) -> Task<bool> {
        Self::open_section(settings, Section::About, cx)
    }

    pub fn open_provider(settings: Entity<Self>, provider: ProviderId, cx: &mut App) -> Task<bool> {
        Self::open_section(settings, Section::Provider(provider), cx)
    }

    pub fn open_speech(settings: Entity<Self>, cx: &mut App) -> Task<bool> {
        Self::open_section(settings, Section::Speech, cx)
    }

    fn open_section(settings: Entity<Self>, section: Section, cx: &mut App) -> Task<bool> {
        let state = settings.read(cx).window.clone();
        if state.opening.get() {
            return Task::ready(false);
        }
        if let Some(handle) = state.handle.get()
            && handle
                .update(cx, |_, window, cx| {
                    let view = gpui::base::Root::read(window, cx).view().clone();
                    if let Ok(settings_window) = view.downcast::<SettingsWindow>() {
                        settings_window.update(cx, |settings_window, cx| {
                            settings_window
                                .search_input
                                .update(cx, |input, cx| input.clean(window, cx));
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
                desktop::set_window_in_dock(window, true, cx);
                let settings_entity = settings.clone();
                let settings = settings.read(cx);
                let updates = settings.updates.clone();
                let general = settings.general.clone();
                let provider_entries = settings.providers.clone();
                cx.new(|cx| {
                    sync_window_theme(settings_entity.clone(), window, cx);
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
                    cx.observe(&updates, |_, _, cx| cx.notify()).detach();
                    cx.observe(&general, |_, _, cx| cx.notify()).detach();
                    cx.observe(&settings_entity, |_, _, cx| cx.notify())
                        .detach();
                    let providers = provider_entries
                        .into_iter()
                        .map(|entry| {
                            let panel = entry.open_panel(window, cx);
                            (entry, panel)
                        })
                        .collect();
                    let focus_handle = cx.focus_handle();
                    focus_handle.focus(window, cx);
                    SettingsWindow {
                        selected: initial_section,
                        speech_select: None,
                        speech_panel: None,
                        search_input,
                        focus_handle,
                        settings: settings_entity,
                        general,
                        providers,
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
    Speech,
    Provider(ProviderId),
    About,
}

impl Section {
    fn page_id(self) -> String {
        match self {
            Self::General => "settings-page-general".to_owned(),
            Self::Speech => "settings-page-speech".to_owned(),
            Self::About => "settings-page-about".to_owned(),
            Self::Provider(id) => format!("settings-page-{}", id.as_str()),
        }
    }
}

pub(crate) struct SettingsWindow {
    selected: Section,
    speech_select: Option<Entity<speech::ProviderSelect>>,
    speech_panel: Option<gpui::AnyView>,
    search_input: Entity<InputState>,
    focus_handle: FocusHandle,
    settings: Entity<AppSettings>,
    general: Entity<GeneralSettings>,
    providers: Vec<(Rc<dyn ProviderSettings>, Box<dyn ProviderPanel>)>,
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

    fn find_provider(
        &self,
        id: ProviderId,
    ) -> Option<&(Rc<dyn ProviderSettings>, Box<dyn ProviderPanel>)> {
        self.providers
            .iter()
            .find(|(entry, _)| entry.provider().id() == id)
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.search_input.read(cx).value().to_string();
        let general_matches = GeneralSettings::has_match(&query);
        let speech_matches = self.settings.read(cx).speech.has_match(&query);
        let about_matches = about::has_match(&query);
        let matching_providers: Vec<ProviderId> = self
            .settings
            .read(cx)
            .provider_ids()
            .into_iter()
            .filter(|&id| {
                self.find_provider(id)
                    .is_some_and(|(_, panel)| panel.has_match(&query, cx))
            })
            .collect();

        let selected_visible = match self.selected {
            Section::General => general_matches,
            Section::Speech => speech_matches,
            Section::About => about_matches,
            Section::Provider(id) => matching_providers.contains(&id),
        };
        let effective_selected = if selected_visible {
            Some(self.selected)
        } else if general_matches {
            Some(Section::General)
        } else if speech_matches {
            Some(Section::Speech)
        } else {
            matching_providers
                .first()
                .copied()
                .map(Section::Provider)
                .or_else(|| about_matches.then_some(Section::About))
        };

        // Recreate the active provider panel on entry, never on ordinary redraws.
        if effective_selected != Some(Section::Speech) {
            self.speech_panel = None;
        }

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
        if speech_matches {
            let provider = self
                .settings
                .read(cx)
                .speech
                .selected()
                .map_or("None", |entry| entry.provider().name);
            sidebar_menu = sidebar_menu.child(
                SidebarMenuItem::new("Speech")
                    .id("speech")
                    .icon(Icon::new(gpui::assets::IconName::Volume2))
                    .accessibility_label(format!("Speech, {provider}"))
                    .suffix(move |_, cx| {
                        Label::new(provider)
                            .id("speech-sidebar-provider")
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .max_w(relative(0.5))
                            .truncate()
                    })
                    .active(effective_selected == Some(Section::Speech))
                    .on_click(cx.listener(|view, _, _, cx| view.select(Section::Speech, cx))),
            );
        }
        if !matching_providers.is_empty() {
            sidebar_menu = sidebar_menu.child(
                SidebarMenuItem::new("Translation Providers")
                    .id("translation-providers")
                    .icon(IconName::Globe)
                    .default_open(true)
                    .click_to_toggle(true)
                    .children(matching_providers.iter().copied().filter_map(|id| {
                        let (entry, _) = self.find_provider(id)?;
                        let provider = entry.provider();
                        let name = provider.name();
                        let enabled = entry.is_enabled(cx);
                        let entry = entry.clone();
                        Some(
                            SidebarMenuItem::new(name)
                                .id(format!("provider-{}", id.as_str()))
                                .active(effective_selected == Some(Section::Provider(id)))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.select(Section::Provider(id), cx);
                                }))
                                .suffix(move |_, _| {
                                    let entry = entry.clone();
                                    Switch::new(format!("provider-enabled-{}", id.as_str()))
                                        .small()
                                        .checked(enabled)
                                        .accessibility_label(format!("Enable {name}"))
                                        .on_change(move |enabled, _, cx| {
                                            cx.stop_propagation();
                                            entry.set_enabled(*enabled, cx);
                                        })
                                }),
                        )
                    })),
            );
        }

        if about_matches {
            sidebar_menu = sidebar_menu.child(
                SidebarMenuItem::new("About")
                    .id("about")
                    .icon(IconName::Info)
                    .when(
                        self.settings.read(cx).updates.read(cx).available(),
                        |item| item.suffix(|_, cx| Label::new("●").text_color(cx.theme().primary)),
                    )
                    .active(effective_selected == Some(Section::About))
                    .on_click(cx.listener(|view, _, _, cx| view.select(Section::About, cx))),
            );
        }

        let sidebar = Sidebar::new("settings-sidebar")
            .w(relative(1.))
            .border_0()
            .collapsible(SidebarCollapsible::None)
            .header(search_header)
            .child(sidebar_menu);

        let content = match effective_selected {
            Some(section) => {
                let header = match section {
                    Section::General => div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .child(heading("General"))
                        .child(GeneralSettings::render_config_button(&self.general))
                        .into_any_element(),
                    Section::Speech => heading("Speech").into_any_element(),
                    Section::About => heading("About").into_any_element(),
                    Section::Provider(id) => match self.find_provider(id) {
                        Some((entry, _)) => {
                            let provider = entry.provider();
                            provider_title(provider, px(24.), heading(provider.name()), cx)
                                .into_any_element()
                        }
                        None => div().into_any_element(),
                    },
                };
                let body = match section {
                    Section::General => {
                        GeneralSettings::render_panel(&self.general, &query, cx).into_any_element()
                    }
                    Section::Speech => self.render_speech(window, cx),
                    Section::About => {
                        about::render(self.settings.read(cx).updates.clone(), cx).into_any_element()
                    }
                    Section::Provider(id) => match self.find_provider(id) {
                        Some((_, panel)) => panel.render(&query, cx),
                        None => div().into_any_element(),
                    },
                };
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px(px(24.))
                            .py(px(16.))
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .child(header),
                    )
                    .child(
                        div()
                            .id(section.page_id())
                            .flex_1()
                            .min_h(px(0.))
                            .min_w(px(0.))
                            .p(px(24.))
                            .child(body)
                            .overflow_y_scrollbar(),
                    )
                    .into_any_element()
            }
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
            .on_action(cx.listener(|view, _: &CloseSettingsWindow, window, cx| {
                view.general
                    .update(cx, |general, cx| general.cancel_recording_shortcut(cx));
                window.remove_window();
            }))
            .on_action(cx.listener(|view, _: &CloseSettings, window, cx| {
                if view.general.read(cx).is_recording_shortcut() {
                    view.general
                        .update(cx, |general, cx| general.cancel_recording_shortcut(cx));
                    return;
                }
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

fn apply_saved_order(
    config: &ConfigFile,
    mut providers: Vec<Rc<dyn ProviderSettings>>,
) -> Vec<Rc<dyn ProviderSettings>> {
    let saved = config.load();
    let Some(saved_ids) = saved["translator_order"].as_array() else {
        return providers;
    };
    let mut ordered = Vec::with_capacity(providers.len());
    for entry in saved_ids {
        let Some(id) = entry.as_str() else {
            continue;
        };
        if let Some(ix) = providers
            .iter()
            .position(|provider| provider.provider().id().as_str() == id)
        {
            ordered.push(providers.remove(ix));
        }
    }
    ordered.extend(providers);
    ordered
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
pub(crate) mod tests;
#[cfg(test)]
pub(crate) use tests::choose_speech_provider;
