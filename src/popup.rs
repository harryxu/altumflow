use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::Instant,
};

#[cfg(test)]
mod tests;

use gpui::{
    AnyWindowHandle, App, Bounds, ClipboardItem, Context, DragMoveEvent, Entity, EntityId,
    KeyBinding, MouseButton, Pixels, SharedString, Size, Task, Window, WindowBounds,
    WindowDecorations, WindowOptions, actions,
    assets::IconName as AssetIconName,
    base::Disableable,
    component::{
        ActiveTheme, Icon, IconName, IndexPath, Sizable,
        accordion::Accordion,
        alert::Alert,
        button::{Button, ButtonVariants, Toggle, ToggleVariants},
        clipboard::Clipboard,
        input::{InputEvent, Textarea, TextareaState},
        scroll::ScrollableElement,
        select::{Select, SelectEvent, SelectState},
        spinner::Spinner,
        window_paddings,
    },
    div,
    prelude::*,
    px, size,
};

use crate::{
    desktop::{self, APP_ID, MAX_SOURCE_BYTES},
    settings::{AppSettings, ProviderChanged, ProviderPlacement, preferences::ConfigFile},
    translation::{Language, ProviderId, TranslationError},
    ui::{SelectOption, follow_system_appearance, provider_title},
};

actions!(
    popup,
    [ClosePopup, CopyTranslation, FocusNext, FocusPrevious]
);

pub type PopupSize = Rc<Cell<Size<Pixels>>>;

#[derive(Clone)]
pub struct PopupPreferences {
    source: Option<Language>,
    target: Language,
    expanded: HashMap<ProviderId, bool>,
    pub pinned: bool,
}

impl PopupPreferences {
    pub(crate) fn load(config: &ConfigFile, providers: &[ProviderId]) -> Self {
        let saved = config.load();
        let mut expanded = HashMap::new();
        for &provider in providers {
            if let Some(value) = saved["translators"][provider.as_str()]["expanded"].as_bool() {
                expanded.insert(provider, value);
            }
        }
        Self {
            source: None,
            target: Language::Chinese,
            expanded,
            pinned: saved["popup"]["pinned"].as_bool().unwrap_or_default(),
        }
    }

    pub fn is_expanded(&self, provider: ProviderId) -> bool {
        self.expanded.get(&provider).copied().unwrap_or(true)
    }

    fn save_expanded(
        config: &ConfigFile,
        provider: ProviderId,
        expanded: bool,
    ) -> std::io::Result<()> {
        config.save_section(
            &["translators", provider.as_str()],
            serde_json::json!({ "expanded": expanded }),
        )
    }
}

type LanguageSelect = SelectState<Vec<SelectOption<Option<Language>>>>;

#[derive(Default)]
enum ProviderResult {
    #[default]
    Empty,
    Loading(Task<()>),
    Ready(Entity<TextareaState>),
    Failed(TranslationError),
}

#[derive(Clone, Copy)]
struct DraggedProvider {
    popup_id: EntityId,
    provider: ProviderId,
}

struct DraggedProviderPreview {
    settings: Entity<AppSettings>,
    provider: ProviderId,
}

impl Render for DraggedProviderPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let title = match self.settings.read(cx).provider(self.provider) {
            Some(provider) => provider_title(provider, px(16.), provider.name()).into_any_element(),
            None => div().into_any_element(),
        };
        div()
            .px(px(12.))
            .py(px(6.))
            .rounded(theme.radius_lg)
            .bg(theme.popover)
            .border_1()
            .border_color(theme.border)
            .shadow_md()
            .text_size(px(14.))
            .text_color(theme.foreground)
            .child(title)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct DropTarget {
    provider: ProviderId,
    placement: ProviderPlacement,
}

pub struct Popup {
    source: Entity<TextareaState>,
    source_dirty: bool,
    source_revision: usize,
    preferences: Rc<RefCell<PopupPreferences>>,
    settings: Entity<AppSettings>,
    results: HashMap<ProviderId, ProviderResult>,
    source_language: Entity<LanguageSelect>,
    target_language: Entity<LanguageSelect>,
    capture_error: Option<SharedString>,
    first_render: Option<Instant>,
    auto_dismiss: bool,
    pin_warning: Option<&'static str>,
    dragged_provider: Option<ProviderId>,
    drop_target: Option<DropTarget>,
}

impl Popup {
    pub fn bind_keys(cx: &mut App) {
        cx.bind_keys([
            KeyBinding::new("escape", ClosePopup, Some("TranslationPopup")),
            KeyBinding::new("ctrl-shift-c", CopyTranslation, Some("TranslationPopup")),
            KeyBinding::new("tab", FocusNext, Some("TranslationPopup")),
            KeyBinding::new("shift-tab", FocusPrevious, Some("TranslationPopup")),
        ]);
    }

    pub fn open(
        source: Result<Option<String>, SharedString>,
        dimensions: PopupSize,
        preferences: Rc<RefCell<PopupPreferences>>,
        settings: Entity<AppSettings>,
        started: Instant,
        auto_dismiss: bool,
        cx: &mut App,
    ) -> Task<anyhow::Result<(AnyWindowHandle, Entity<Self>)>> {
        let bounds = Bounds::centered(None, dimensions.get(), cx);
        gpui::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("Altumflow".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_decorations: Some(WindowDecorations::Client),
                window_min_size: Some(size(px(320.), px(300.))),
                app_id: Some(APP_ID.to_owned()),
                is_minimizable: false,
                app_owns_titlebar_drag: true,
                ..Default::default()
            },
            cx,
            move |window, cx| {
                cx.new(|cx| {
                    follow_system_appearance(window, cx);
                    let input = cx.new(|cx| {
                        let mut input =
                            TextareaState::new(window, cx).placeholder("Enter source text");
                        input.set_submit_on_enter(true, cx);
                        input
                    });
                    let (initial_source, initial_target, initial_pinned) = {
                        let prefs = preferences.borrow();
                        (prefs.source, prefs.target, prefs.pinned)
                    };
                    let source_language = Self::language_select(true, initial_source, window, cx);
                    let target_language =
                        Self::language_select(false, Some(initial_target), window, cx);
                    cx.subscribe_in(&input, window, |popup: &mut Self, _, event, window, cx| {
                        match event {
                            InputEvent::Change => popup.source_changed(window, cx),
                            InputEvent::PressEnter { shift: false, .. } => {
                                popup.submit_source(window, cx);
                            }
                            _ => {}
                        }
                    })
                    .detach();
                    cx.subscribe_in(
                        &settings,
                        window,
                        |popup: &mut Self, _, event: &ProviderChanged, window, cx| {
                            let provider = event.0;
                            popup.results.remove(&provider);
                            if popup.preferences.borrow().is_expanded(provider) {
                                popup.translate(provider, window, cx);
                            }
                            cx.notify();
                        },
                    )
                    .detach();
                    cx.observe(&settings, |_, _, cx| cx.notify()).detach();
                    AppSettings::observe_font_size(&settings, cx);
                    cx.observe_window_bounds(window, move |_, window, _| {
                        let viewport = window.viewport_size();
                        let insets = window_paddings(window);
                        dimensions.set(size(
                            viewport.width - insets.left - insets.right,
                            viewport.height - insets.top - insets.bottom,
                        ));
                    })
                    .detach();
                    if !desktop::is_hyprland() {
                        let mut has_focused = window.is_window_active();
                        let mut restore_pin = initial_pinned;
                        cx.observe_window_activation(
                            window,
                            move |popup: &mut Self, window, cx| {
                                if window.is_window_active() {
                                    has_focused = true;
                                    if std::mem::take(&mut restore_pin)
                                        && popup.preferences.borrow().pinned
                                    {
                                        popup.apply_pin(true, cx);
                                    }
                                } else if popup.should_auto_dismiss()
                                    && has_focused
                                    && !popup.settings.read(cx).window_is_open()
                                {
                                    window.remove_window();
                                }
                            },
                        )
                        .detach();
                    }
                    let mut popup = Self {
                        source: input,
                        source_dirty: false,
                        source_revision: 0,
                        preferences,
                        settings,
                        results: Default::default(),
                        source_language,
                        target_language,
                        capture_error: None,
                        first_render: None,
                        auto_dismiss,
                        pin_warning: None,
                        dragged_provider: None,
                        drop_target: None,
                    };
                    popup.replace(source, started, window, cx);
                    popup
                })
            },
        )
    }

    fn should_auto_dismiss(&self) -> bool {
        self.auto_dismiss && !self.preferences.borrow().pinned
    }

    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_task(AppSettings::open(self.settings.clone(), cx), window, cx);
    }

    fn open_provider_settings(
        &mut self,
        provider: ProviderId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_settings_task(
            AppSettings::open_provider(self.settings.clone(), provider, cx),
            window,
            cx,
        );
    }

    fn open_settings_task(&self, open: Task<bool>, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |popup, cx| {
            if open.await {
                let _ = popup.update_in(cx, |popup, window, _| {
                    if popup.should_auto_dismiss() {
                        window.remove_window();
                    }
                });
            }
        })
        .detach();
    }

    fn apply_pin(&mut self, pinned: bool, cx: &mut Context<Self>) {
        self.pin_warning = desktop::set_popup_pinned(pinned, self.auto_dismiss)
            .err()
            .map(|error| {
                eprintln!("Could not change popup stacking order: {error:#}");
                "Could not change the window’s stacking order."
            });
        cx.notify();
    }

    fn set_pinned(&mut self, pinned: bool, cx: &mut Context<Self>) {
        self.apply_pin(pinned, cx);
        self.preferences.borrow_mut().pinned = pinned;
        let config = self.settings.read(cx).config();
        if let Err(error) = config.save_section(&["popup"], serde_json::json!({ "pinned": pinned }))
        {
            eprintln!("Could not save popup pin: {error}");
            self.pin_warning = Some("Could not save the pin setting for next time.");
        }
    }

    pub fn replace(
        &mut self,
        source: Result<Option<String>, SharedString>,
        started: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.first_render = Some(started);
        self.source_revision += 1;
        self.capture_error = None;
        let text = match source {
            Ok(text) => text.unwrap_or_default(),
            Err(error) => {
                self.capture_error = Some(error);
                String::new()
            }
        };
        self.source.update(cx, |input, cx| {
            let end = text.len();
            input.set_value(text, window, cx);
            input.set_selected_range(end..end, cx);
            input.focus(window, cx);
        });
        self.source_dirty = false;
        self.clear_results();
        self.translate_expanded(window, cx);
    }

    fn source_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.source.read(cx);
        let text = input.value();
        if text.len() > MAX_SOURCE_BYTES && !input.is_composing() {
            // Remove overflow near the insertion point without splitting UTF-8.
            let overflow = text.len() - MAX_SOURCE_BYTES;
            let cursor = input.selected_range().end;
            let end = if cursor >= overflow {
                cursor
            } else {
                text.len()
            };
            let start = text.floor_char_boundary(end - overflow);
            self.source.update(cx, |input, cx| {
                input.set_selected_range(start..end, cx);
                input.replace("", window, cx);
            });
        }
        self.capture_error = None;
        self.source_dirty = true;
        self.source_revision += 1;
        cx.notify();
    }

    fn submit_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.source.read(cx);
        if input.is_composing() || input.value().len() > MAX_SOURCE_BYTES {
            return;
        }
        if std::mem::take(&mut self.source_dirty) {
            self.clear_results();
        }
        self.translate_expanded(window, cx);
    }

    fn clear_results(&mut self) {
        // Dropping pending tasks cancels them before a result can reach the popup.
        self.results.clear();
    }

    fn translate_expanded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let providers = self.settings.read(cx).provider_ids();
        for provider in providers {
            if self.preferences.borrow().is_expanded(provider) {
                self.translate(provider, window, cx);
            }
        }
        cx.notify();
    }

    fn translate(&mut self, provider: ProviderId, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.source.read(cx);
        let text = input.value();
        if self.source_dirty || text.trim().is_empty() || input.is_composing() {
            return;
        }

        let Some(backend) = self.settings.read(cx).backend(provider, cx) else {
            return;
        };
        let (source, target) = {
            let prefs = self.preferences.borrow();
            (prefs.source, prefs.target)
        };
        let request =
            cx.background_spawn(async move { backend.translate(text.trim(), source, target) });
        self.results.insert(
            provider,
            ProviderResult::Loading(cx.spawn_in(window, async move |popup, cx| {
                let result = request.await;
                let _ = popup.update_in(cx, |popup, window, cx| {
                    let entry = match result {
                        Ok(translated) => ProviderResult::Ready(cx.new(|cx| {
                            TextareaState::new(window, cx)
                                .auto_grow(1, usize::MAX)
                                .default_value(translated.text)
                        })),
                        Err(error) => ProviderResult::Failed(error),
                    };
                    popup.results.insert(provider, entry);
                    cx.notify();
                });
            })),
        );
    }

    fn set_provider_expanded(
        &mut self,
        provider: ProviderId,
        expanded: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        {
            let mut prefs = self.preferences.borrow_mut();
            if prefs.is_expanded(provider) == expanded {
                return;
            }
            prefs.expanded.insert(provider, expanded);
        }
        let config = self.settings.read(cx).config();
        if let Err(error) = PopupPreferences::save_expanded(&config, provider, expanded) {
            eprintln!("Could not save the translation provider panel state: {error}");
        }
        if expanded
            && matches!(
                self.results.get(&provider),
                None | Some(ProviderResult::Empty | ProviderResult::Failed(_))
            )
        {
            self.translate(provider, window, cx);
        }
        cx.notify();
    }

    fn language_select(
        source: bool,
        selected: Option<Language>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<LanguageSelect> {
        let options: Vec<_> = source
            .then_some(SelectOption {
                label: "Auto detect",
                value: None,
            })
            .into_iter()
            .chain(Language::ALL.map(|language| SelectOption {
                label: language.name(),
                value: Some(language),
            }))
            .collect();
        let selected = options.iter().position(|option| option.value == selected);
        let select =
            cx.new(|cx| SelectState::new(options, selected.map(IndexPath::new), window, cx));
        cx.subscribe_in(&select, window, move |popup, _, event, window, cx| {
            if let SelectEvent::Confirm(Some(language)) = event {
                let changed = {
                    let mut prefs = popup.preferences.borrow_mut();
                    let previous = (prefs.source, prefs.target);
                    if source {
                        prefs.source = *language;
                    } else if let Some(language) = language {
                        prefs.target = *language;
                    }
                    previous != (prefs.source, prefs.target)
                };
                if !popup.source_dirty && changed {
                    popup.clear_results();
                    popup.translate_expanded(window, cx);
                }
            }
        })
        .detach();
        select
    }

    fn swap_languages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (new_source, new_target) = {
            let mut prefs = self.preferences.borrow_mut();
            let Some(source) = prefs.source else {
                return;
            };
            prefs.source = Some(prefs.target);
            prefs.target = source;
            (prefs.source, prefs.target)
        };

        self.source_language.update(cx, |select, cx| {
            select.set_selected_value(&new_source, window, cx);
        });
        self.target_language.update(cx, |select, cx| {
            select.set_selected_value(&Some(new_target), window, cx);
        });

        self.clear_results();
        self.submit_source(window, cx);
        cx.notify();
    }

    fn default_drop_placement(
        &self,
        dragged: ProviderId,
        target: ProviderId,
        cx: &App,
    ) -> ProviderPlacement {
        let ids = self.settings.read(cx).provider_ids();
        let dragged_ix = ids.iter().position(|&id| id == dragged);
        let target_ix = ids.iter().position(|&id| id == target);
        match (dragged_ix, target_ix) {
            (Some(from), Some(to)) if from > to => ProviderPlacement::Before,
            _ => ProviderPlacement::After,
        }
    }

    fn provider_card(
        &self,
        id: ProviderId,
        reorderable: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let expanded = self.preferences.borrow().is_expanded(id);
        let settings = self.settings.read(cx);
        let text_size = settings.font_size(cx);
        let popup_id = cx.entity_id();
        let drag_active = cx.has_active_drag();
        let is_dragged = drag_active && self.dragged_provider == Some(id);
        let drop_placement = self
            .drop_target
            .filter(|target| drag_active && target.provider == id)
            .map(|target| target.placement);

        let (provider_name, provider_header) = match settings.provider(id) {
            Some(provider) => (
                provider.name(),
                provider_title(provider, px(16.), provider.name()).into_any_element(),
            ),
            None => ("", div().into_any_element()),
        };
        let title = if reorderable {
            let settings_entity = self.settings.clone();
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .id(format!("provider-drag-handle-{}", id.as_str()))
                        .on_drag(
                            DraggedProvider {
                                popup_id,
                                provider: id,
                            },
                            move |drag, _, _, cx| {
                                cx.new(|_| DraggedProviderPreview {
                                    settings: settings_entity.clone(),
                                    provider: drag.provider,
                                })
                            },
                        )
                        .child(
                            Button::new(format!("provider-drag-{}", id.as_str()))
                                .icon(
                                    Icon::new(AssetIconName::GripVertical)
                                        .xsmall()
                                        .text_color(theme.muted_foreground),
                                )
                                .ghost()
                                .xsmall()
                                .cursor_grab()
                                .accessibility_label(format!("Reorder {provider_name}"))
                                .tooltip("Drag to reorder")
                                .on_click(|_, _, cx| cx.stop_propagation()),
                        ),
                )
                .child(provider_header)
                .into_any_element()
        } else {
            provider_header
        };
        let content = match self.results.get(&id).unwrap_or(&ProviderResult::Empty) {
            ProviderResult::Ready(text) => div()
                .text_size(text_size)
                .line_height(text_size * 1.35)
                .child(
                    Textarea::new(text)
                        .aria_label("Translated text")
                        .appearance(false)
                        .readonly(true)
                        .text_size(text_size)
                        .line_height(text_size * 1.35),
                )
                .child(
                    Clipboard::new(("copy-result", text.entity_id()))
                        .accessibility_label("Copy translation")
                        .tooltip("Copy translation")
                        .value(text.read(cx).value()),
                )
                .into_any_element(),
            ProviderResult::Failed(error) => {
                let mut content = div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(Alert::error("translation-error", error.message()));
                if error.is_configuration() {
                    content = content.child(
                        div().flex().justify_end().child(
                            Button::new(format!("provider-config-settings-{}", id.as_str()))
                                .small()
                                .outline()
                                .label("Settings")
                                .on_click(cx.listener(move |popup, _, window, cx| {
                                    popup.open_provider_settings(id, window, cx);
                                })),
                        ),
                    );
                }
                content.into_any_element()
            }
            ProviderResult::Loading(task) => {
                // The owned task keeps the request alive until it completes or is replaced.
                let _pending = task;
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_color(theme.muted_foreground)
                    .child(Spinner::new().xsmall())
                    .child("Translating…")
                    .into_any_element()
            }
            ProviderResult::Empty => div().into_any_element(),
        };

        let accordion = Accordion::new(format!("provider-{}", id.as_str()))
            .bordered(true)
            .bg(theme.muted)
            .item(|item| item.title(title).open(expanded).child(content))
            .on_toggle_click(cx.listener(move |popup, open: &[usize], window, cx| {
                popup.set_provider_expanded(id, !open.is_empty(), window, cx);
            }));

        div()
            .id(format!("provider-card-{}", id.as_str()))
            .relative()
            .when(is_dragged, |card| card.opacity(0.5))
            .when(reorderable, |card| {
                card.on_drag_move(cx.listener(
                    move |popup, event: &DragMoveEvent<DraggedProvider>, _, cx| {
                        let drag = event.drag(cx);
                        if drag.popup_id != cx.entity_id() {
                            return;
                        }
                        let mut changed = false;
                        if popup.dragged_provider != Some(drag.provider) {
                            popup.dragged_provider = Some(drag.provider);
                            changed = true;
                        }
                        if event.bounds.contains(&event.event.position) {
                            let next = if drag.provider == id {
                                None
                            } else {
                                let center_y = event.bounds.center().y;
                                let placement = if event.event.position.y < center_y {
                                    ProviderPlacement::Before
                                } else if event.event.position.y > center_y {
                                    ProviderPlacement::After
                                } else {
                                    popup.default_drop_placement(drag.provider, id, cx)
                                };
                                Some(DropTarget {
                                    provider: id,
                                    placement,
                                })
                            };
                            if popup.drop_target != next {
                                popup.drop_target = next;
                                changed = true;
                            }
                        } else if popup
                            .drop_target
                            .is_some_and(|target| target.provider == id)
                        {
                            popup.drop_target = None;
                            changed = true;
                        }
                        if changed {
                            cx.notify();
                        }
                    },
                ))
                .on_drop(cx.listener(
                    move |popup, drag: &DraggedProvider, _, cx| {
                        if drag.popup_id != cx.entity_id() {
                            return;
                        }
                        let placement = popup
                            .drop_target
                            .take()
                            .filter(|target| target.provider == id)
                            .map(|target| target.placement)
                            .unwrap_or_else(|| popup.default_drop_placement(drag.provider, id, cx));
                        popup.dragged_provider = None;
                        if drag.provider != id {
                            popup.settings.update(cx, |settings, cx| {
                                settings.move_provider(drag.provider, id, placement, cx);
                            });
                        }
                        cx.notify();
                    },
                ))
            })
            .child(accordion)
            .when_some(drop_placement, |card, placement| {
                let indicator = div()
                    .absolute()
                    .left(px(4.))
                    .right(px(4.))
                    .h(px(2.))
                    .rounded_full()
                    .bg(theme.primary);
                card.child(match placement {
                    ProviderPlacement::Before => indicator.top(px(-5.)),
                    ProviderPlacement::After => indicator.bottom(px(-5.)),
                })
            })
    }
}

impl Render for Popup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(started) = self.first_render.take()
            && std::env::var_os("ALTUMFLOW_TRACE").is_some()
        {
            eprintln!(
                "popup-render-start-ms={:.2}",
                started.elapsed().as_secs_f64() * 1000.
            );
        }
        self.content(cx)
    }
}

impl Popup {
    fn content(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let text_size = self.settings.read(cx).font_size(cx);
        let source_text = self.source.read(cx).value();
        let source = div()
            .rounded(theme.radius_lg)
            .bg(theme.muted)
            .p(px(11.))
            .child(
                div()
                    .text_size(text_size)
                    .line_height(text_size * 1.35)
                    .child(
                        Textarea::new(&self.source)
                            .aria_label("Source text")
                            .appearance(false)
                            .h(px(84.))
                            .text_size(text_size)
                            .line_height(text_size * 1.35)
                            .on_paste({
                                let source = self.source.clone();
                                move |clipboard, window, cx| {
                                    let Some(text) = clipboard.text() else {
                                        return false;
                                    };
                                    source.update(cx, |input, cx| {
                                        let available = MAX_SOURCE_BYTES.saturating_sub(
                                            input.value().len() - input.selected_range().len(),
                                        );
                                        let end =
                                            text.floor_char_boundary(text.len().min(available));
                                        input.replace(&text[..end], window, cx);
                                    });
                                    true
                                }
                            }),
                    ),
            )
            .children(
                self.capture_error
                    .iter()
                    .cloned()
                    .map(|error| Alert::error("capture-error", error)),
            )
            .child(if source_text.is_empty() {
                Button::new("copy-source")
                    .icon(IconName::Copy)
                    .ghost()
                    .xsmall()
                    .accessibility_label("Copy source")
                    .disabled(true)
                    .into_any_element()
            } else {
                Clipboard::new(("copy-source", self.source_revision))
                    .accessibility_label("Copy source")
                    .tooltip("Copy source")
                    .value(source_text)
                    .into_any_element()
            });
        let has_source_language = self.preferences.borrow().source.is_some();
        let languages = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                Select::new(&self.source_language)
                    .id("source-language")
                    .accessibility_label("Source language")
                    .flex_1()
                    .min_w(px(0.)),
            )
            .child(
                Button::new("swap-languages")
                    .icon(AssetIconName::ArrowLeftRight)
                    .ghost()
                    .accessibility_label("Swap languages")
                    .tooltip(if has_source_language {
                        "Swap languages"
                    } else {
                        "Choose a source language to swap"
                    })
                    .disabled(!has_source_language)
                    .on_click(cx.listener(|popup, _, window, cx| {
                        popup.swap_languages(window, cx);
                    })),
            )
            .child(
                Select::new(&self.target_language)
                    .id("target-language")
                    .accessibility_label("Target language")
                    .flex_1()
                    .min_w(px(0.)),
            );
        let settings = self.settings.read(cx);
        let all_providers = settings.provider_ids();
        let providers: Vec<ProviderId> = all_providers
            .iter()
            .copied()
            .filter(|&provider| settings.backend(provider, cx).is_some())
            .collect();
        let no_available_providers = providers.is_empty();
        let reorderable = providers.len() > 1;
        let source = div().flex_shrink_0().px(px(10.)).pt(px(8.)).child(source);
        let scroll = div()
            .id("translation-scroll")
            .flex_1()
            .min_h(px(0.))
            .px(px(10.))
            .pt(px(8.))
            .pb(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(languages)
                    .children(
                        providers
                            .into_iter()
                            .map(|provider| self.provider_card(provider, reorderable, cx)),
                    )
                    .when(no_available_providers, |content| {
                        let any_enabled = all_providers
                            .iter()
                            .copied()
                            .any(|provider| settings.provider_enabled(provider, cx));
                        content.child(
                            div()
                                .rounded(theme.radius_lg)
                                .bg(theme.muted)
                                .p(px(12.))
                                .flex()
                                .flex_col()
                                .items_start()
                                .gap(px(8.))
                                .child(div().text_color(theme.muted_foreground).child(
                                    if any_enabled {
                                        "No translation providers are configured."
                                    } else {
                                        "No translation providers are enabled."
                                    },
                                ))
                                .child(
                                    Button::new("open-provider-settings")
                                        .label("Open Settings")
                                        .small()
                                        .on_click(cx.listener(|popup, _, window, cx| {
                                            popup.open_settings(window, cx);
                                        })),
                                ),
                        )
                    }),
            )
            .overflow_y_scrollbar();
        let pinned = self.preferences.borrow().pinned;
        let pin_icon = if pinned {
            Icon::new(AssetIconName::Pin)
        } else {
            Icon::new(AssetIconName::Pin).text_color(theme.muted_foreground)
        };
        let toolbar = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .h(px(36.))
            .pr(px(13.))
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                        cx.stop_propagation();
                        window.start_window_move();
                    }),
            )
            .child(
                Toggle::new("pin")
                    .icon(pin_icon.small())
                    .ghost()
                    .small()
                    .checked(pinned)
                    .tooltip(if pinned {
                        "Unpin window"
                    } else {
                        "Pin window on top"
                    })
                    .on_click(cx.listener(|popup, pinned: &bool, _, cx| {
                        popup.set_pinned(*pinned, cx);
                    })),
            )
            .child(
                Button::new("settings")
                    .icon(IconName::Settings)
                    .ghost()
                    .small()
                    .accessibility_label("Settings")
                    .tooltip("Settings")
                    .on_click(cx.listener(|popup, _, window, cx| {
                        popup.open_settings(window, cx);
                    })),
            )
            .child(
                Button::new("close")
                    .icon(IconName::Close)
                    .ghost()
                    .small()
                    .accessibility_label("Close")
                    .tooltip("Close")
                    .on_click(|_, window, _| window.remove_window()),
            );
        div()
            .id("translation-popup")
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .text_size(px(15.))
            .line_height(px(22.))
            .key_context("TranslationPopup")
            .on_action(|_: &ClosePopup, window, _| window.remove_window())
            .on_action(cx.listener(|popup, _: &CopyTranslation, _, cx| {
                let prefs = popup.preferences.borrow();
                let providers = popup.settings.read(cx).provider_ids();
                if let Some(text) =
                    providers
                        .into_iter()
                        .find_map(|provider| match popup.results.get(&provider) {
                            Some(ProviderResult::Ready(text)) if prefs.is_expanded(provider) => {
                                Some(text)
                            }
                            _ => None,
                        })
                {
                    let value = text.read(cx).value();
                    if !value.is_empty() {
                        cx.write_to_clipboard(ClipboardItem::new_string(value.to_string()));
                    }
                }
            }))
            .on_action(|_: &FocusNext, window, cx| window.focus_next(cx))
            .on_action(|_: &FocusPrevious, window, cx| window.focus_prev(cx))
            .child(toolbar)
            .children(
                self.pin_warning
                    .map(|warning| Alert::warning("pin-warning", warning)),
            )
            .child(source)
            .child(scroll)
    }
}
