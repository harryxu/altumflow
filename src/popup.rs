use std::{cell::Cell, rc::Rc, time::Instant};

use gpui::{
    Anchor, AnchoredPositionMode, AnyElement, App, Bounds, ClipboardItem, Context, CursorStyle,
    Entity, FocusHandle, FontWeight, Hsla, KeyBinding, MouseButton, PathBuilder, Pixels,
    ResizeEdge, SharedString, Size, Task, TitlebarOptions, Window, WindowAppearance, WindowBounds,
    WindowDecorations, WindowHandle, WindowOptions, actions, anchored, canvas, deferred, div,
    point, prelude::*, px, rgb, rgba, size,
};

use crate::{
    desktop::APP_ID,
    settings::{ProviderChanged, AppSettings},
    source_input::{SourceChanged, SourceInput},
    translation::{Language, Provider},
};

actions!(
    popup,
    [
        ClosePopup,
        TranslateSource,
        CopyTranslation,
        FocusNext,
        FocusPrevious
    ]
);

pub type PopupSize = Rc<Cell<Size<Pixels>>>;

#[derive(Clone, Copy)]
pub struct PopupPreferences {
    source: Option<Language>,
    target: Language,
    expanded: [bool; Provider::ALL.len()],
}

impl Default for PopupPreferences {
    fn default() -> Self {
        Self {
            source: None,
            target: Language::Chinese,
            expanded: [true; Provider::ALL.len()],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LanguageMenu {
    Source,
    Target,
}

#[derive(Default)]
enum ProviderResult {
    #[default]
    Empty,
    Loading(Task<()>),
    Ready(Entity<SourceInput>),
    Failed(&'static str),
}

pub struct Popup {
    source: Entity<SourceInput>,
    source_dirty: bool,
    preferences: Rc<Cell<PopupPreferences>>,
    settings: Entity<AppSettings>,
    results: [ProviderResult; Provider::ALL.len()],
    menu: Option<LanguageMenu>,
    menu_focus: [FocusHandle; 2],
    provider_focus: [FocusHandle; Provider::ALL.len()],
    capture_error: Option<SharedString>,
    first_render: Option<Instant>,
}

impl Popup {
    pub fn bind_keys(cx: &mut App) {
        cx.bind_keys([
            KeyBinding::new("escape", ClosePopup, Some("TranslationPopup")),
            KeyBinding::new("enter", TranslateSource, Some("SourceInput")),
            KeyBinding::new("ctrl-enter", TranslateSource, Some("SourceInput")),
            KeyBinding::new("ctrl-shift-c", CopyTranslation, Some("TranslationPopup")),
            KeyBinding::new("tab", FocusNext, Some("TranslationPopup")),
            KeyBinding::new("shift-tab", FocusPrevious, Some("TranslationPopup")),
        ]);
    }

    pub fn open(
        source: Result<Option<String>, SharedString>,
        dimensions: PopupSize,
        preferences: Rc<Cell<PopupPreferences>>,
        settings: Entity<AppSettings>,
        started: Instant,
        dismiss_on_focus_loss: bool,
        cx: &mut App,
    ) -> Task<anyhow::Result<WindowHandle<Self>>> {
        let bounds = Bounds::centered(None, dimensions.get(), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Altumflow".into()),
                    ..Default::default()
                }),
                window_decorations: Some(WindowDecorations::Client),
                window_min_size: Some(size(px(320.), px(300.))),
                app_id: Some(APP_ID.to_owned()),
                is_minimizable: false,
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    let input = cx.new(SourceInput::new);
                    let sync_colors =
                        |popup: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                            let color = Colors::for_appearance(window.appearance());
                            popup.source.update(cx, |input, cx| {
                                input.set_colors(color.muted, color.accent, color.selection);
                                cx.notify();
                            });
                            for result in &popup.results {
                                if let ProviderResult::Ready(text) = result {
                                    text.update(cx, |input, cx| {
                                        input.set_colors(color.muted, color.accent, color.selection);
                                        cx.notify();
                                    });
                                }
                            }
                        };
                    cx.subscribe(&input, |popup: &mut Self, _, _: &SourceChanged, cx| {
                        popup.capture_error = None;
                        popup.source_dirty = true;
                        cx.notify();
                    })
                    .detach();
                    cx.subscribe(
                        &settings,
                        |popup: &mut Self, _, event: &ProviderChanged, cx| {
                            let provider = event.0;
                            popup.results[provider.index()] = ProviderResult::Empty;
                            if popup.preferences.get().expanded[provider.index()] {
                                popup.translate(provider, cx);
                            }
                            cx.notify();
                        },
                    )
                    .detach();
                    AppSettings::observe_font_size(&settings, cx);
                    cx.observe_window_bounds(window, move |_, window, _| {
                        dimensions.set(window.viewport_size());
                    })
                    .detach();
                    cx.observe_window_appearance(window, sync_colors).detach();
                    if dismiss_on_focus_loss {
                        let mut has_focused = window.is_window_active();
                        cx.observe_window_activation(window, move |popup: &mut Self, window, cx| {
                            if window.is_window_active() {
                                has_focused = true;
                            } else if has_focused && !popup.settings.read(cx).window_is_open() {
                                window.remove_window();
                            }
                        })
                        .detach();
                    }
                    let mut popup = Self {
                        source: input,
                        source_dirty: false,
                        preferences,
                        settings,
                        results: Default::default(),
                        menu: None,
                        menu_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
                        provider_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
                        capture_error: None,
                        first_render: None,
                    };
                    sync_colors(&mut popup, window, cx);
                    popup.replace(source, started, window, cx);
                    popup
                })
            },
        )
    }

    pub fn replace(
        &mut self,
        source: Result<Option<String>, SharedString>,
        started: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.first_render = Some(started);
        self.menu = None;
        self.capture_error = None;
        let text = match source {
            Ok(text) => text.unwrap_or_default(),
            Err(error) => {
                self.capture_error = Some(error);
                String::new()
            }
        };
        let focus = self.source.update(cx, |input, cx| {
            input.reset(text, window, cx);
            input.focus.clone()
        });
        focus.focus(window, cx);
        self.source_dirty = false;
        self.clear_results();
        self.translate_expanded(cx);
    }

    fn clear_results(&mut self) {
        // Replacing a pending task cancels it before a result can reach the popup.
        self.results = Default::default();
    }

    fn translate_expanded(&mut self, cx: &mut Context<Self>) {
        let preferences = self.preferences.get();
        for provider in Provider::ALL {
            if preferences.expanded[provider.index()] {
                self.translate(provider, cx);
            }
        }
        cx.notify();
    }

    fn translate(&mut self, provider: Provider, cx: &mut Context<Self>) {
        let input = self.source.read(cx);
        if self.source_dirty || input.text.trim().is_empty() || input.is_composing() {
            return;
        }

        let Some(backend) = self.settings.read(cx).backend(provider, cx) else {
            return;
        };
        let text = input.text.clone();
        let preferences = self.preferences.get();
        let request = cx.background_spawn(async move {
            backend.translate(text.trim(), preferences.source, preferences.target)
        });
        self.results[provider.index()] =
            ProviderResult::Loading(cx.spawn(async move |popup, cx| {
                let result = request.await;
                let _ = popup.update(cx, |popup, cx| {
                    popup.results[provider.index()] = match result {
                        Ok(translated) => {
                            let color = Colors::for_appearance(cx.window_appearance());
                            ProviderResult::Ready(cx.new(|cx| {
                                SourceInput::translated(translated.text, color.selection, cx)
                            }))
                        }
                        Err(message) => ProviderResult::Failed(message),
                    };
                    cx.notify();
                });
            }));
    }

    fn toggle_provider(&mut self, provider: Provider, cx: &mut Context<Self>) {
        let mut preferences = self.preferences.get();
        let index = provider.index();
        preferences.expanded[index] = !preferences.expanded[index];
        self.preferences.set(preferences);
        if preferences.expanded[index]
            && matches!(
                self.results[index],
                ProviderResult::Empty | ProviderResult::Failed(_)
            )
        {
            self.translate(provider, cx);
        }
        self.menu = None;
        cx.notify();
    }

    fn select_language(
        &mut self,
        menu: LanguageMenu,
        language: Option<Language>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut preferences = self.preferences.get();
        let changed = match (menu, language) {
            (LanguageMenu::Source, selected) => {
                let changed = preferences.source != selected;
                preferences.source = selected;
                changed
            }
            (LanguageMenu::Target, Some(selected)) => {
                let changed = preferences.target != selected;
                preferences.target = selected;
                changed
            }
            (LanguageMenu::Target, None) => false,
        };
        self.preferences.set(preferences);
        self.menu_focus[menu.index()].focus(window, cx);
        self.menu = None;
        if changed && !self.source_dirty {
            self.clear_results();
            self.translate_expanded(cx);
        } else {
            cx.notify();
        }
    }

    fn copy(&self, provider: Option<Provider>, cx: &mut App) {
        let text = match provider {
            None => Some(&self.source.read(cx).text),
            Some(provider) => match &self.results[provider.index()] {
                ProviderResult::Ready(text) => Some(&text.read(cx).text),
                _ => None,
            },
        };
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        }
    }

    fn menu_button(
        &self,
        menu: LanguageMenu,
        label: &'static str,
        color: Colors,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let focus = self.menu_focus[menu.index()].clone();
        let open = self.menu == Some(menu);
        let button = activate(
            div()
                .id(menu.index())
                .role(gpui::accesskit::Role::Button)
                .track_focus(&focus)
                .aria_label(if menu == LanguageMenu::Source {
                    format!("Source language, {label}")
                } else {
                    format!("Target language, {label}")
                })
                .aria_expanded(open)
                .w_full()
                .h(px(42.))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .rounded(px(9.))
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .cursor_default()
                .hover(move |style| style.bg(color.hover))
                .focus_visible(move |style| style.bg(color.hover))
                .child(label)
                .child(icon(Icon::Chevron, color.muted)),
            cx.listener(move |popup, _: &(), window, cx| {
                focus.focus(window, cx);
                popup.menu = (popup.menu != Some(menu)).then_some(menu);
                cx.notify();
            }),
        );
        div()
            .relative()
            .flex_1()
            .min_w(px(0.))
            .child(button)
            .when(open, |slot| {
                slot.child(deferred(
                    anchored()
                        .anchor(Anchor::TopLeft)
                        .position_mode(AnchoredPositionMode::Local)
                        .position(point(px(4.), px(4.)))
                        .snap_to_window_with_margin(px(8.))
                        .child(self.language_options(menu, color, cx)),
                ))
            })
    }

    fn language_options(
        &self,
        menu: LanguageMenu,
        color: Colors,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let mut options = div()
            .id(("language-options", menu.index()))
            .flex()
            .flex_col()
            .w(px(154.))
            .p(px(4.))
            .bg(color.base)
            .rounded(px(9.))
            .border_1()
            .border_color(color.separator)
            .role(gpui::accesskit::Role::ListBox);
        let preferences = self.preferences.get();
        for language in std::iter::once(None)
            .filter(|_| menu == LanguageMenu::Source)
            .chain(Language::ALL.into_iter().map(Some))
        {
            let label = language.map_or("Auto detect", Language::name);
            let selected = match menu {
                LanguageMenu::Source => language == preferences.source,
                LanguageMenu::Target => language == Some(preferences.target),
            };
            options = options.child(activate(
                control(label, label, color)
                    .tab_stop(true)
                    .role(gpui::accesskit::Role::ListBoxOption)
                    .aria_selected(selected)
                    .when(selected, |button| {
                        button.bg(color.hover).text_color(color.accent)
                    }),
                cx.listener(move |popup, _: &(), window, cx| {
                    popup.select_language(menu, language, window, cx)
                }),
            ));
        }
        options
    }

    fn provider_card(
        &self,
        provider: Provider,
        color: Colors,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let index = provider.index();
        let expanded = self.preferences.get().expanded[index];
        let focus = self.provider_focus[index].clone();
        let row = activate(
            div()
                .id(provider.name())
                .track_focus(&focus)
                .role(gpui::accesskit::Role::Button)
                .aria_expanded(expanded)
                .rounded(px(12.))
                .h(px(44.))
                .flex()
                .items_center()
                .justify_between()
                .px(px(13.))
                .cursor_default()
                .hover(move |style| style.bg(color.hover))
                .focus_visible(move |style| style.bg(color.hover))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(provider.name()),
                )
                .child(icon(
                    if expanded {
                        Icon::Chevron
                    } else {
                        Icon::ChevronRight
                    },
                    color.muted,
                )),
            cx.listener(move |popup, _: &(), window, cx| {
                focus.focus(window, cx);
                popup.toggle_provider(provider, cx);
            }),
        );
        let mut card = div().bg(color.panel).rounded(px(12.)).child(row);
        if expanded {
            let (result, can_copy) = match &self.results[index] {
                ProviderResult::Ready(text) => (text.clone().into_any_element(), true),
                ProviderResult::Failed(message) => (div().child(*message).into_any_element(), false),
                ProviderResult::Loading(task) => {
                    // The owned task keeps the request alive until it completes or is replaced.
                    let _pending = task;
                    (div().child("Translating…").into_any_element(), false)
                }
                ProviderResult::Empty => return card,
            };
            let text_size = if can_copy { self.settings.read(cx).font_size(cx) } else { px(14.) };
            card = card.child(
                div()
                    .px(px(13.))
                    .pb(px(9.))
                    .child(
                        div()
                            .id(("result", index))
                            .min_h(px(39.))
                            .text_size(text_size)
                            .line_height(text_size * 1.35)
                            .text_color(if can_copy { color.text } else { color.muted })
                            .child(result),
                    )
                    .child(copy_button(
                        ("copy-result", index),
                        "Copy translation",
                        can_copy,
                        color,
                        cx.listener(move |popup, _: &(), _, cx| popup.copy(Some(provider), cx)),
                    )),
            );
        }
        card
    }
}

impl LanguageMenu {
    fn index(self) -> usize {
        match self {
            Self::Source => 0,
            Self::Target => 1,
        }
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
        // GPUI's default lifecycle provides the current desktop appearance to each frame.
        let color = Colors::for_appearance(cx.window_appearance());
        let preferences = self.preferences.get();
        let text_size = self.settings.read(cx).font_size(cx);
        let source = div()
            .rounded(px(12.))
            .bg(color.panel)
            .p(px(11.))
            .child(
                div()
                    .text_size(text_size)
                    .line_height(text_size * 1.35)
                    .child(self.source.clone()),
            )
            .children(self.capture_error.iter().cloned().map(|error| {
                div()
                    .text_size(px(13.))
                    .text_color(color.muted)
                    .child(error)
            }))
            .child(copy_button(
                "copy-source",
                "Copy source",
                !self.source.read(cx).text.is_empty(),
                color,
                cx.listener(|popup, _: &(), _, cx| popup.copy(None, cx)),
            ));
        let languages = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .bg(color.panel)
            .rounded(px(12.))
            .p(px(3.))
            .child(self.menu_button(
                LanguageMenu::Source,
                preferences.source.map_or("Auto detect", Language::name),
                color,
                cx,
            ))
            .child(icon(Icon::Direction, color.muted))
            .child(self.menu_button(LanguageMenu::Target, preferences.target.name(), color, cx));
        let settings = self.settings.read(cx);
        let mut providers = Provider::ALL.into_iter()
            .filter(|&provider| settings.backend(provider, cx).is_some())
            .peekable();
        let no_available_providers = providers.peek().is_none();
        let scroll = div()
            .id("translation-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .px(px(10.))
            .pb(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(source)
                    .child(languages)
                    .children(
                        providers.map(|provider| self.provider_card(provider, color, cx)),
                    )
                    .when(no_available_providers, |content| {
                        let any_enabled = Provider::ALL.into_iter()
                            .any(|provider| settings.provider_enabled(provider, cx));
                        content.child(
                            div()
                                .rounded(px(12.))
                                .bg(color.panel)
                                .px(px(13.))
                                .py(px(12.))
                                .flex()
                                .flex_col()
                                .items_start()
                                .gap(px(8.))
                                .child(
                                    div().text_color(color.muted).child(if any_enabled {
                                        "No translation providers are configured."
                                    } else {
                                        "No translation providers are enabled."
                                    }),
                                )
                                .child(activate(
                                    control("open-provider-settings", "Open Settings", color)
                                        .bg(color.base)
                                        .text_color(color.accent)
                                        .min_h(px(30.))
                                        .flex()
                                        .items_center()
                                        .tab_index(0),
                                    cx.listener(|popup, _: &(), _, cx| {
                                        AppSettings::open(popup.settings.clone(), cx);
                                    }),
                                )),
                        )
                    }),
            );
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(36.))
            .px(px(13.))
            .gap(px(9.))
            .child(
                div()
                    .h_full()
                    .flex_1()
                    .flex()
                    .items_center()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
                    .child("Altumflow"),
            )
            .child(icon_button("settings", "Settings", Icon::Settings, color,
                cx.listener(|popup, _: &(), _, cx| AppSettings::open(popup.settings.clone(), cx)),
            ))
            .child(icon_button("close", "Close", Icon::Close, color,
                |_, window, _| window.remove_window(),
            ));
        div()
            .id("translation-popup")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(color.base)
            .text_color(color.text)
            .text_size(px(15.))
            .line_height(px(22.))
            .key_context("TranslationPopup")
            .on_click(cx.listener(|popup, _: &gpui::ClickEvent, _, cx| {
                if popup.menu.take().is_some() {
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|popup, _: &ClosePopup, window, cx| {
                if let Some(menu) = popup.menu.take() {
                    popup.menu_focus[menu.index()].focus(window, cx);
                    cx.notify();
                } else {
                    window.remove_window();
                }
            }))
            .on_action(cx.listener(|popup, _: &TranslateSource, _, cx| {
                if !popup.source.read(cx).is_composing() {
                    if std::mem::take(&mut popup.source_dirty) {
                        popup.clear_results();
                    }
                    popup.translate_expanded(cx);
                }
            }))
            .on_action(cx.listener(|popup, _: &CopyTranslation, _, cx| {
                let expanded = popup.preferences.get().expanded;
                let provider = Provider::ALL.into_iter().find(|provider| {
                    let index = provider.index();
                    expanded[index] && matches!(popup.results[index], ProviderResult::Ready(_))
                });
                if provider.is_some() {
                    popup.copy(provider, cx);
                }
            }))
            .on_action(|_: &FocusNext, window, cx| window.focus_next(cx))
            .on_action(|_: &FocusPrevious, window, cx| window.focus_prev(cx))
            .child(header)
            .child(scroll)
            .child(
                div()
                    .absolute()
                    .right_0()
                    .bottom_0()
                    .size(px(14.))
                    .cursor(CursorStyle::ResizeUpLeftDownRight)
                    .child(
                        div()
                            .absolute()
                            .right(px(3.))
                            .bottom(px(3.))
                            .size(px(6.))
                            .border_r_1()
                            .border_b_1()
                            .border_color(color.muted),
                    )
                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                        window.start_window_resize(ResizeEdge::BottomRight)
                    }),
            )
    }
}

pub(crate) fn activate(
    button: gpui::Stateful<gpui::Div>,
    action: impl Fn(&(), &mut Window, &mut App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let action = Rc::new(action);
    let click = action.clone();
    button
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            click(&(), window, cx);
        })
        .on_key_down(move |event, window, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                action(&(), window, cx);
            }
        })
}

pub(crate) fn control(
    id: impl Into<gpui::ElementId>,
    label: &'static str,
    color: Colors,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .px(px(7.))
        .py(px(3.))
        .rounded(px(6.))
        .cursor_default()
        .role(gpui::accesskit::Role::Button)
        .text_size(px(13.))
        .hover(move |style| style.bg(color.hover))
        .focus_visible(move |style| style.bg(color.hover))
        .child(label)
}

pub(crate) fn icon_button(
    id: &'static str,
    label: &'static str,
    glyph: Icon,
    color: Colors,
    action: impl Fn(&(), &mut Window, &mut App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    activate(
        div()
            .id(id)
            .role(gpui::accesskit::Role::Button)
            .aria_label(label)
            .size(px(26.))
            .rounded(px(5.))
            .flex()
            .items_center()
            .justify_center()
            .tab_index(0)
            .hover(move |style| style.bg(color.hover))
            .focus_visible(move |style| style.bg(color.hover))
            .child(icon(glyph, color.text)),
        action,
    )
}

fn copy_button(
    id: impl Into<gpui::ElementId>,
    label: &'static str,
    enabled: bool,
    color: Colors,
    action: impl Fn(&(), &mut Window, &mut App) + 'static,
) -> AnyElement {
    let button = div()
        .id(id)
        .role(gpui::accesskit::Role::Button)
        .aria_label(label)
        .size(px(24.))
        .rounded(px(5.))
        .cursor_default()
        .flex()
        .items_center()
        .justify_center()
        .child(icon(Icon::Copy, color.muted));
    if enabled {
        activate(
            button
                .tab_stop(true)
                .hover(move |style| style.bg(color.hover))
                .focus_visible(move |style| style.bg(color.hover)),
            action,
        )
        .into_any_element()
    } else {
        button.opacity(0.65).into_any_element()
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Icon {
    Close,
    Settings,
    Copy,
    Chevron,
    ChevronRight,
    Direction,
}

pub(crate) fn icon(icon: Icon, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let origin = bounds.origin;
            let offset = |x, y| origin + point(px(x), px(y));
            let mut path = PathBuilder::stroke(px(1.35));
            match icon {
                Icon::Close => {
                    path.move_to(offset(3.5, 3.5));
                    path.line_to(offset(11.5, 11.5));
                    path.move_to(offset(11.5, 3.5));
                    path.line_to(offset(3.5, 11.5));
                }
                Icon::Settings => {
                    for index in 0..32 {
                        let angle = index as f32 * std::f32::consts::TAU / 32.;
                        let radius = if index % 4 < 2 { 6.5 } else { 5. };
                        let vertex = offset(7.5 + radius * angle.cos(), 7.5 + radius * angle.sin());
                        if index == 0 { path.move_to(vertex); } else { path.line_to(vertex); }
                    }
                    path.close();
                    path.move_to(offset(9.5, 7.5));
                    for index in 1..12 {
                        let angle = index as f32 * std::f32::consts::TAU / 12.;
                        path.line_to(offset(7.5 + 2. * angle.cos(), 7.5 + 2. * angle.sin()));
                    }
                    path.close();
                }
                Icon::Copy => {
                    path.move_to(offset(5., 5.));
                    path.line_to(offset(5., 2.));
                    path.line_to(offset(13., 2.));
                    path.line_to(offset(13., 10.));
                    path.line_to(offset(10., 10.));
                    path.move_to(offset(2., 5.));
                    path.line_to(offset(10., 5.));
                    path.line_to(offset(10., 13.));
                    path.line_to(offset(2., 13.));
                    path.close();
                }
                Icon::Chevron => {
                    path.move_to(offset(4., 6.));
                    path.line_to(offset(7.5, 9.5));
                    path.line_to(offset(11., 6.));
                }
                Icon::Direction => {
                    path.move_to(offset(2., 7.5));
                    path.line_to(offset(12., 7.5));
                    path.move_to(offset(8.5, 4.));
                    path.line_to(offset(12., 7.5));
                    path.line_to(offset(8.5, 11.));
                }
                Icon::ChevronRight => {
                    path.move_to(offset(6., 4.));
                    path.line_to(offset(9.5, 7.5));
                    path.line_to(offset(6., 11.));
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .size(px(15.))
    .flex_none()
}

#[derive(Clone, Copy)]
pub(crate) struct Colors {
    pub(crate) base: Hsla,
    pub(crate) panel: Hsla,
    pub(crate) text: Hsla,
    pub(crate) muted: Hsla,
    pub(crate) separator: Hsla,
    hover: Hsla,
    pub(crate) accent: Hsla,
    pub(crate) selection: Hsla,
}

impl Colors {
    pub(crate) fn for_appearance(appearance: WindowAppearance) -> Self {
        if matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ) {
            Self {
                base: rgb(0x1d2125).into(),
                panel: rgb(0x292e34).into(),
                text: rgb(0xf0f3f5).into(),
                muted: rgb(0xb9c4ce).into(),
                separator: rgb(0x555e69).into(),
                hover: rgb(0x37414b).into(),
                accent: rgb(0x91bdf1).into(),
                selection: rgba(0x438ad960).into(),
            }
        } else {
            Self {
                base: rgb(0xf7f8fa).into(),
                panel: rgb(0xebeef2).into(),
                text: rgb(0x20262e).into(),
                muted: rgb(0x4b5868).into(),
                separator: rgb(0xc8d0da).into(),
                hover: rgb(0xdce3ec).into(),
                accent: rgb(0x225998).into(),
                selection: rgba(0x488eed45).into(),
            }
        }
    }
}
