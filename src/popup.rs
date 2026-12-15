use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::Arc, time::Instant};

mod reorder;
mod speech;
#[cfg(test)]
mod tests;
mod view;

#[cfg(any(target_os = "macos", test))]
use gpui::{DisplayId, Point};
use gpui::{
    AnyWindowHandle, App, Bounds, Context, Entity, KeyBinding, Pixels, SharedString, Size,
    Task, Window, WindowBounds, WindowDecorations, WindowOptions, actions,
    component::{
        IndexPath,
        input::{InputEvent, TextareaState},
        scroll::{Scrollbar, ScrollbarMode},
        searchable_list::SearchableVec,
        select::{SelectEvent, SelectState},
        window_paddings,
    },
    prelude::*,
    px, size,
};

use crate::{
    desktop::{APP_ID, PopupHost},
    settings::{AppSettings, ProviderChanged, SpeechChanged},
    translation::{
        Language, MAX_SOURCE_BYTES, ProviderId, overflow_removal_range,
        workflow::{TranslationRequest, TranslationStatus, TranslationWorkflow},
    },
    ui::{SelectOption, sync_window_theme},
};

use reorder::ProviderDragState;
use speech::SpeechState;

actions!(
    popup,
    [
        ClosePopup,
        CopyTranslation,
        FocusNext,
        FocusPrevious,
        OpenPopupSettings
    ]
);

#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SavedPopupPosition {
    pub display_id: DisplayId,
    pub origin: Point<Pixels>,
}

#[derive(Clone)]
pub struct PopupSession {
    #[cfg(target_os = "macos")]
    pub position: Option<SavedPopupPosition>,
    pub size: Size<Pixels>,
    pub source: Option<Language>,
    pub target: Language,
}

impl Default for PopupSession {
    fn default() -> Self {
        Self {
            #[cfg(target_os = "macos")]
            position: None,
            size: size(px(520.), px(508.)),
            source: None,
            target: Language::Chinese,
        }
    }
}

#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PopupPlacement {
    pub(crate) display_id: Option<DisplayId>,
    pub(crate) bounds: Bounds<Pixels>,
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn resolve_popup_placement(
    saved: Option<SavedPopupPosition>,
    popup_size: Size<Pixels>,
    displays: &[(DisplayId, Bounds<Pixels>)],
    fallback_display: Option<DisplayId>,
    fallback_centered: Bounds<Pixels>,
) -> PopupPlacement {
    if let Some(saved) = saved
        && let Some((_, display_bounds)) = displays.iter().find(|(id, _)| *id == saved.display_id)
    {
        let candidate = Bounds::new(saved.origin, popup_size);
        if display_bounds.intersects(&candidate) {
            return PopupPlacement {
                display_id: Some(saved.display_id),
                bounds: candidate,
            };
        }
    }
    PopupPlacement {
        display_id: fallback_display,
        bounds: fallback_centered,
    }
}

type LanguageSelect = SelectState<SearchableVec<SelectOption<Option<Language>>>>;

pub struct Popup {
    source: Entity<TextareaState>,
    speech: SpeechState,
    workflow: TranslationWorkflow,
    session: Rc<RefCell<PopupSession>>,
    settings: Entity<AppSettings>,
    host: Arc<dyn PopupHost>,
    tasks: HashMap<ProviderId, Task<()>>,
    result_views: HashMap<ProviderId, Entity<TextareaState>>,
    source_language: Entity<LanguageSelect>,
    target_language: Entity<LanguageSelect>,
    first_render: Option<Instant>,
    auto_dismiss: bool,
    pin_warning: Option<&'static str>,
    pin_generation: u64,
    pin_task: Option<Task<()>>,
    drag: ProviderDragState,
    hovered_header: Option<ProviderId>,
}

impl Popup {
    pub fn bind_keys(cx: &mut App) {
        #[cfg(target_os = "macos")]
        const COPY_TRANSLATION_KEY: &str = "cmd-shift-c";
        #[cfg(not(target_os = "macos"))]
        const COPY_TRANSLATION_KEY: &str = "ctrl-shift-c";

        cx.bind_keys([
            KeyBinding::new("escape", ClosePopup, Some("TranslationPopup")),
            KeyBinding::new(COPY_TRANSLATION_KEY, CopyTranslation, Some("TranslationPopup")),
            KeyBinding::new("tab", FocusNext, Some("TranslationPopup")),
            KeyBinding::new("shift-tab", FocusPrevious, Some("TranslationPopup")),
        ]);
        #[cfg(target_os = "macos")]
        cx.bind_keys([
            KeyBinding::new("cmd-w", ClosePopup, Some("TranslationPopup")),
            KeyBinding::new("cmd-,", OpenPopupSettings, Some("TranslationPopup")),
        ]);
    }

    pub fn open(
        source: Result<Option<String>, SharedString>,
        session: Rc<RefCell<PopupSession>>,
        settings: Entity<AppSettings>,
        host: Arc<dyn PopupHost>,
        started: Instant,
        auto_dismiss: bool,
        cx: &mut App,
    ) -> Task<anyhow::Result<(AnyWindowHandle, Entity<Self>)>> {
        let popup_size = session.borrow().size;
        #[cfg(target_os = "macos")]
        let (display_id, bounds) = {
            let displays: Vec<_> = cx
                .displays()
                .into_iter()
                .map(|d| (d.id(), d.bounds()))
                .collect();
            let fallback_display = crate::desktop::active_display_id()
                .filter(|id| displays.iter().any(|(display_id, _)| display_id == id));
            let fallback_centered = Bounds::centered(fallback_display, popup_size, cx);
            let placement = resolve_popup_placement(
                session.borrow().position,
                popup_size,
                &displays,
                fallback_display,
                fallback_centered,
            );
            (placement.display_id, placement.bounds)
        };
        #[cfg(not(target_os = "macos"))]
        let (display_id, bounds) = (None, Bounds::centered(None, popup_size, cx));
        gpui::open_window(
            WindowOptions {
                display_id,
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
                    sync_window_theme(settings.clone(), window, cx);
                    let input = cx.new(|cx| {
                        let mut input = TextareaState::new(window, cx)
                            .auto_grow(1, 3)
                            .placeholder("Enter source text");
                        input.set_scrollbar_renderer(Some(Rc::new(|context, _, _| {
                            Scrollbar::vertical(&context)
                                .mode(ScrollbarMode::Always)
                                .into_any_element()
                        })));
                        input.set_submit_on_enter(true, cx);
                        input
                    });
                    let (initial_source, initial_target) = {
                        let session = session.borrow();
                        (session.source, session.target)
                    };
                    let initial_pinned = settings.read(cx).popup_pinned();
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
                            popup.tasks.remove(&provider);
                            popup.result_views.remove(&provider);
                            if popup.hovered_header == Some(provider) {
                                popup.hovered_header = None;
                            }
                            let should_translate = {
                                let settings = popup.settings.read(cx);
                                settings.provider_expanded(provider)
                                    && settings.backend(provider, cx).is_some()
                            };
                            if let Some(request) =
                                popup.workflow.on_provider_changed(provider, should_translate)
                            {
                                popup.dispatch_requests(vec![request], window, cx);
                            }
                            cx.notify();
                        },
                    )
                    .detach();
                    cx.subscribe(&settings, |popup: &mut Self, _, _: &SpeechChanged, cx| {
                        popup.speech.reset();
                        cx.notify();
                    })
                    .detach();
                    cx.observe(&settings, |_, _, cx| cx.notify()).detach();
                    AppSettings::observe_font_size(&settings, cx);
                    let session_for_bounds = session.clone();
                    cx.observe_window_bounds(window, move |_, window, cx| {
                        let viewport = window.viewport_size();
                        let insets = window_paddings(window);
                        let mut session = session_for_bounds.borrow_mut();
                        #[cfg(target_os = "macos")]
                        if let Some(display) = window.display(cx) {
                            session.position = Some(SavedPopupPosition {
                                display_id: display.id(),
                                origin: window.bounds().origin,
                            });
                        }
                        #[cfg(not(target_os = "macos"))]
                        let _ = cx;
                        session.size = size(
                            viewport.width - insets.left - insets.right,
                            viewport.height - insets.top - insets.bottom,
                        );
                    })
                    .detach();
                    #[cfg(target_os = "macos")]
                    {
                        let session_for_display = session.clone();
                        cx.observe_window_display(window, move |_, window, cx| {
                            if let Some(display) = window.display(cx) {
                                session_for_display.borrow_mut().position =
                                    Some(SavedPopupPosition {
                                        display_id: display.id(),
                                        origin: window.bounds().origin,
                                    });
                            }
                        })
                        .detach();
                    }
                    if !host.manages_dismiss_and_pin_on_open() {
                        let mut has_focused = window.is_window_active();
                        let mut restore_pin = initial_pinned;
                        cx.observe_window_activation(
                            window,
                            move |popup: &mut Self, window, cx| {
                                if window.is_window_active() {
                                    has_focused = true;
                                    if std::mem::take(&mut restore_pin)
                                        && popup.settings.read(cx).popup_pinned()
                                    {
                                        popup.apply_pin(true, cx);
                                    }
                                } else if popup.should_auto_dismiss(cx)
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
                        speech: SpeechState::new(window, cx),
                        workflow: TranslationWorkflow::new(initial_source, initial_target),
                        session,
                        settings,
                        host,
                        tasks: HashMap::new(),
                        result_views: HashMap::new(),
                        source_language,
                        target_language,
                        first_render: None,
                        auto_dismiss,
                        pin_warning: None,
                        pin_generation: 0,
                        pin_task: None,
                        drag: ProviderDragState::default(),
                        hovered_header: None,
                    };
                    popup.replace(source, started, window, cx);
                    popup
                })
            },
        )
    }

    fn should_auto_dismiss(&self, cx: &App) -> bool {
        self.auto_dismiss && !self.settings.read(cx).popup_pinned()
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
                let _ = popup.update_in(cx, |popup, window, cx| {
                    if popup.should_auto_dismiss(cx) {
                        window.remove_window();
                    }
                });
            }
        })
        .detach();
    }

    fn apply_pin(&mut self, pinned: bool, cx: &mut Context<Self>) {
        self.pin_generation += 1;
        let generation = self.pin_generation;
        self.pin_warning = None;
        let host = self.host.clone();
        let auto_dismiss = self.auto_dismiss;
        let request = cx
            .background_executor()
            .spawn(async move { host.set_pinned(pinned, auto_dismiss) });
        self.pin_task = Some(cx.spawn(async move |popup, cx| {
            let result = request.await;
            let _ = popup.update(cx, |popup, cx| {
                if popup.pin_generation != generation {
                    return;
                }
                if let Err(error) = result {
                    eprintln!("Could not change popup stacking order: {error:#}");
                    if popup.pin_warning.is_none() {
                        popup.pin_warning = Some("Could not change the window’s stacking order.");
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn set_pinned(&mut self, pinned: bool, cx: &mut Context<Self>) {
        self.apply_pin(pinned, cx);
        let save_result = self
            .settings
            .update(cx, |settings, cx| settings.set_popup_pinned(pinned, cx));
        if let Err(error) = save_result {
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
        self.stop_speech();
        self.first_render = Some(started);
        let expanded = self.active_expanded_providers(cx);
        let (text, requests) = self
            .workflow
            .replace_source(source.map_err(|error| error.to_string()), &expanded);
        let text = text.to_owned();
        self.source.update(cx, |input, cx| {
            let end = text.len();
            input.set_value(text, window, cx);
            input.set_selected_range(end..end, cx);
            input.focus(window, cx);
        });
        self.clear_results();
        self.dispatch_requests(requests, window, cx);
        cx.notify();
    }

    fn source_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_speech();
        let input = self.source.read(cx);
        let text = input.value();
        if !input.is_composing()
            && let Some(range) =
                overflow_removal_range(&text, input.selected_range().end, MAX_SOURCE_BYTES)
        {
            self.source.update(cx, |input, cx| {
                input.set_selected_range(range, cx);
                input.replace("", window, cx);
            });
        }
        let updated = self.source.read(cx).value().to_string();
        self.workflow.mark_source_edited(updated);
        cx.notify();
    }

    fn submit_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.source.read(cx).is_composing() {
            return;
        }
        let expanded = self.active_expanded_providers(cx);
        let (cleared, requests) = self.workflow.submit(&expanded);
        if cleared {
            self.clear_results();
        }
        self.dispatch_requests(requests, window, cx);
        cx.notify();
    }

    fn clear_results(&mut self) {
        // Dropping pending tasks cancels in-flight work; RequestId also rejects stale results.
        self.tasks.clear();
        self.result_views.clear();
    }

    fn active_expanded_providers(&self, cx: &App) -> Vec<ProviderId> {
        let settings = self.settings.read(cx);
        settings
            .provider_ids()
            .into_iter()
            .filter(|&provider| {
                settings.provider_expanded(provider) && settings.backend(provider, cx).is_some()
            })
            .collect()
    }

    fn dispatch_requests(
        &mut self,
        requests: Vec<TranslationRequest>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.source.read(cx).is_composing() {
            return;
        }
        for req in requests {
            let Some(backend) = self.settings.read(cx).backend(req.provider, cx) else {
                continue;
            };
            let provider = req.provider;
            let request_id = req.id;
            let request = cx.background_spawn(async move {
                backend.translate(&req.text, req.source_language, req.target_language)
            });
            self.result_views.remove(&provider);
            self.tasks.insert(
                provider,
                cx.spawn_in(window, async move |popup, cx| {
                    let result = request.await;
                    let _ = popup.update_in(cx, |popup, window, cx| {
                        if !popup.workflow.complete_request(provider, request_id, result) {
                            return;
                        }
                        if let TranslationStatus::Ready(text) = popup.workflow.status(provider) {
                            let text = text.clone();
                            popup.result_views.insert(
                                provider,
                                cx.new(|cx| {
                                    TextareaState::new(window, cx)
                                        .auto_grow(1, usize::MAX)
                                        .default_value(text)
                                }),
                            );
                        } else {
                            popup.result_views.remove(&provider);
                        }
                        cx.notify();
                    });
                }),
            );
        }
    }

    fn set_provider_expanded(
        &mut self,
        provider: ProviderId,
        expanded: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let changed = self.settings.update(cx, |settings, cx| {
            settings.set_provider_expanded(provider, expanded, cx)
        });
        if !changed {
            return;
        }
        if expanded
            && self.settings.read(cx).backend(provider, cx).is_some()
            && let Some(request) = self.workflow.on_provider_expanded(provider)
        {
            self.dispatch_requests(vec![request], window, cx);
        }
        cx.notify();
    }

    fn set_hovered_header(
        &mut self,
        provider: ProviderId,
        hovered: bool,
        cx: &mut Context<Self>,
    ) {
        let changed = if hovered {
            self.hovered_header.replace(provider) != Some(provider)
        } else if self.hovered_header == Some(provider) {
            self.hovered_header = None;
            true
        } else {
            false
        };
        if changed {
            cx.notify();
        }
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
        let select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(options),
                selected.map(IndexPath::new),
                window,
                cx,
            )
            .searchable(true)
        });
        cx.subscribe_in(&select, window, move |popup, _, event, window, cx| {
            if let SelectEvent::Confirm(Some(language)) = event {
                let (next_source, next_target) = if source {
                    (*language, popup.workflow.target_language())
                } else if let Some(target) = *language {
                    (popup.workflow.source_language(), target)
                } else {
                    return;
                };
                if popup.workflow.source_language() != next_source {
                    popup.stop_speech();
                }
                let expanded = popup.active_expanded_providers(cx);
                let (changed, requests) =
                    popup
                        .workflow
                        .set_languages(next_source, next_target, &expanded);
                if changed {
                    {
                        let mut session = popup.session.borrow_mut();
                        session.source = next_source;
                        session.target = next_target;
                    }
                    if !requests.is_empty() {
                        popup.clear_results();
                        popup.dispatch_requests(requests, window, cx);
                    }
                    cx.notify();
                }
            }
        })
        .detach();
        select
    }

    fn swap_languages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.source.read(cx).is_composing() {
            return;
        }
        let expanded = self.active_expanded_providers(cx);
        let Some((new_source, new_target, requests)) = self.workflow.swap_languages(&expanded)
        else {
            return;
        };
        self.stop_speech();
        {
            let mut session = self.session.borrow_mut();
            session.source = new_source;
            session.target = new_target;
        }

        self.source_language.update(cx, |select, cx| {
            select.set_selected_value(&new_source, window, cx);
        });
        self.target_language.update(cx, |select, cx| {
            select.set_selected_value(&Some(new_target), window, cx);
        });

        self.clear_results();
        self.dispatch_requests(requests, window, cx);
        cx.notify();
    }
}
