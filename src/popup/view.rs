use gpui::{
    ClipboardItem, Context, DragMoveEvent, Entity, EntityId, MouseButton, TestSupportExt as _,
    Window,
    assets::IconName as AssetIconName,
    base::{
        Accordion as BaseAccordion, AccordionHeader as BaseAccordionHeader,
        AccordionItem as BaseAccordionItem, AccordionPanel as BaseAccordionPanel, AccordionTrigger,
        Disableable, LogicalStyledExt as _, MotionReveal, StyledExt as _, h_flex, spring,
    },
    component::{
        ActiveTheme, Icon, IconName, Selectable, Sizable,
        alert::Alert,
        button::{Button, ButtonVariants, DropdownButton},
        clipboard::Clipboard,
        input::Textarea,
        menu::PopupMenuItem,
        scroll::ScrollableElement,
        select::Select,
        spinner::Spinner,
    },
    div, percentage,
    prelude::*,
    px, rems,
};

use crate::{
    desktop::PopupMode,
    settings::{AppSettings, ProviderPlacement},
    translation::{MAX_SOURCE_BYTES, ProviderId, clamp_paste_str, workflow::TranslationStatus},
    ui::{provider_icon, provider_title},
};

use super::{ClosePopup, CopyTranslation, FocusNext, FocusPrevious, OpenPopupSettings, Popup};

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
            Some(provider) => {
                provider_title(provider, px(16.), provider.name(), cx).into_any_element()
            }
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

impl Render for Popup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(started) = self.first_render.take()
            && std::env::var_os("ALTUMFLOW_TRACE").is_some()
        {
            eprintln!(
                "popup-render-start-ms={:.2}",
                started.elapsed().as_secs_f64() * 1000.
            );
        }
        self.content(window, cx)
    }
}

impl Popup {
    fn provider_card(
        &self,
        id: ProviderId,
        reorderable: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (expanded, text_size) = {
            let settings = self.settings.read(cx);
            (settings.provider_expanded(id), settings.font_size(cx))
        };
        let spring_control = cx.theme().motion_tokens().spring_control;
        let progress = spring(
            (id.as_str(), "accordion-panel"),
            if expanded { 1. } else { 0. },
            spring_control,
            window,
            cx,
        );

        let theme = cx.theme();
        let settings = self.settings.read(cx);
        let popup_id = cx.entity_id();
        let drag_active = cx.has_active_drag();
        let is_dragged = self.drag.is_dragged(id, drag_active);
        let drop_placement = self.drag.drop_placement(id, drag_active);

        let provider = settings.provider(id);
        let provider_name = provider.map_or("", |provider| provider.name());
        let show_drag_handle = reorderable && self.hovered_title == Some(id);
        let leading_slot = if show_drag_handle {
            let settings_entity = self.settings.clone();
            div()
                .id(format!("provider-drag-handle-{}", id.as_str()))
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .size(px(20.))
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
                )
                .into_any_element()
        } else {
            match provider {
                Some(provider) => div()
                    .id(format!("provider-icon-{}", id.as_str()))
                    .test_support()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .size(px(20.))
                    .child(provider_icon(provider, px(16.), cx))
                    .into_any_element(),
                None => div().flex_shrink_0().size(px(20.)).into_any_element(),
            }
        };
        let title = div()
            .id(format!("provider-title-{}", id.as_str()))
            .flex()
            .items_center()
            .gap(px(8.))
            .when(reorderable, |title| {
                title.on_hover(cx.listener(move |popup, hovered: &bool, _, cx| {
                    popup.set_hovered_title(id, *hovered, cx);
                }))
            })
            .child(leading_slot)
            .child(provider_name);
        let content = match self.workflow.status(id) {
            TranslationStatus::Ready(_) => match self.result_views.get(&id) {
                Some(text) => div()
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
                None => div().into_any_element(),
            },
            TranslationStatus::Failed(error) => {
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
            TranslationStatus::Loading(_) => div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_color(theme.muted_foreground)
                .child(Spinner::new().xsmall())
                .child("Translating…")
                .into_any_element(),
            TranslationStatus::Empty => div().into_any_element(),
        };

        let popup = cx.weak_entity();
        let trigger = AccordionTrigger::new(("trigger", 0usize))
            .open(expanded)
            .h_flex()
            .flex_row_dir(cx)
            .justify_between()
            .gap_3()
            .font_medium()
            .py_2()
            .px_3()
            .when(expanded, |this| this.text_color(theme.foreground))
            .child(
                h_flex()
                    .flex_row_dir(cx)
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(title),
            )
            .child(
                Icon::new(IconName::ChevronDown)
                    .xsmall()
                    .flex_none()
                    .text_color(theme.muted_foreground)
                    .rotate(percentage(if expanded { 0.5 } else { 0. })),
            )
            .on_change(move |open, _, window, cx| {
                let _ = popup.update(cx, |popup, cx| {
                    popup.set_provider_expanded(id, open, window, cx);
                });
            });

        let header = div()
            .id(format!("provider-header-{}", id.as_str()))
            .test_support()
            .w_full()
            .child(
                BaseAccordionHeader::new(trigger)
                    .id(("header", 0usize))
                    .w_full(),
            );

        let panel = BaseAccordionPanel::new()
            .id(("panel", 0usize))
            .open(expanded)
            .keep_mounted(progress != 0. || cx.reduce_motion())
            .w_full()
            .child(MotionReveal::new(
                format!("provider-content-{}", id.as_str()),
                progress,
                div().pb_2().px_3().child(content).into_any_element(),
            ));

        let accordion = BaseAccordion::new(format!("provider-{}", id.as_str()))
            .v_flex()
            .size_full()
            .border_1()
            .border_color(theme.border)
            .rounded(theme.radius_lg)
            .overflow_hidden()
            .bg(theme.muted)
            .child(
                div().flex_1().child(
                    BaseAccordionItem::new()
                        .v_flex()
                        .w_full()
                        .bg(theme.accordion)
                        .overflow_hidden()
                        .text_size(rems(0.875))
                        .child(header)
                        .child(panel),
                ),
            );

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
                        let ordered_ids = popup.settings.read(cx).provider_ids();
                        if popup.drag.on_drag_move(
                            drag.provider,
                            id,
                            event.bounds.contains(&event.event.position),
                            f32::from(event.event.position.y),
                            f32::from(event.bounds.center().y),
                            &ordered_ids,
                        ) {
                            cx.notify();
                        }
                    },
                ))
                .on_drop(cx.listener(
                    move |popup, drag: &DraggedProvider, _, cx| {
                        if drag.popup_id != cx.entity_id() {
                            return;
                        }
                        let ordered_ids = popup.settings.read(cx).provider_ids();
                        if let Some(mv) = popup.drag.on_drop(drag.provider, id, &ordered_ids) {
                            popup.settings.update(cx, |settings, cx| {
                                settings.move_provider(mv.dragged, mv.target, mv.placement, cx);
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

    fn source_section(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let text_size = self.settings.read(cx).font_size(cx);
        let source_text = self.source.read(cx).value();
        let card = div()
            .rounded(theme.radius_lg)
            .bg(theme.muted)
            .p(px(11.))
            .child(
                div()
                    .id("source-text")
                    .test_support()
                    .text_size(text_size)
                    .line_height(text_size * 1.35)
                    .child(
                        Textarea::new(&self.source)
                            .aria_label("Source text")
                            .appearance(false)
                            .text_size(text_size)
                            .line_height(text_size * 1.35)
                            .on_paste({
                                let source = self.source.clone();
                                move |clipboard, window, cx| {
                                    let Some(text) = clipboard.text() else {
                                        return false;
                                    };
                                    source.update(cx, |input, cx| {
                                        let clamped = clamp_paste_str(
                                            &text,
                                            input.value().len(),
                                            input.selected_range().len(),
                                            MAX_SOURCE_BYTES,
                                        );
                                        input.replace(clamped, window, cx);
                                    });
                                    true
                                }
                            }),
                    ),
            )
            .children(
                self.workflow
                    .capture_error()
                    .map(|error| Alert::error("capture-error", error.to_owned())),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(self.speech_button(&source_text, cx))
                    .child(if source_text.is_empty() {
                        Button::new("copy-source")
                            .icon(IconName::Copy)
                            .ghost()
                            .xsmall()
                            .accessibility_label("Copy source")
                            .disabled(true)
                            .into_any_element()
                    } else {
                        Clipboard::new(("copy-source", self.workflow.source_revision()))
                            .accessibility_label("Copy source")
                            .tooltip("Copy source")
                            .value(source_text)
                            .into_any_element()
                    }),
            )
            .children(self.speech_error(cx));
        div().flex_shrink_0().px(px(10.)).pt(px(8.)).child(card)
    }

    fn language_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        let has_source_language = self.workflow.source_language().is_some();
        div()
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
            )
    }

    fn empty_providers_notice(&self, any_enabled: bool, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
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
            )
    }

    fn results_scroll(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (providers, any_enabled) = {
            let settings = self.settings.read(cx);
            let all_providers = settings.provider_ids();
            let providers: Vec<ProviderId> = all_providers
                .iter()
                .copied()
                .filter(|&provider| settings.backend(provider, cx).is_some())
                .collect();
            let any_enabled = all_providers
                .iter()
                .copied()
                .any(|provider| settings.provider_enabled(provider, cx));
            (providers, any_enabled)
        };
        let no_available_providers = providers.is_empty();
        let reorderable = providers.len() > 1;
        let mut cards = Vec::with_capacity(providers.len());
        for provider in providers {
            cards.push(self.provider_card(provider, reorderable, window, cx));
        }
        div()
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
                    .child(self.language_bar(cx))
                    .children(cards)
                    .when(no_available_providers, |content| {
                        content.child(self.empty_providers_notice(any_enabled, cx))
                    }),
            )
            .overflow_y_scrollbar()
    }

    fn toolbar(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let settings = self.settings.read(cx);
        let mode = settings.popup_mode();
        let target = settings.pin_target();
        let popup = cx.weak_entity();
        let icon = match mode {
            PopupMode::Popup => Icon::new(AssetIconName::Pin).text_color(theme.muted_foreground),
            PopupMode::Window => Icon::new(AssetIconName::AppWindow),
            PopupMode::AlwaysOnTop => Icon::new(AssetIconName::Pin),
        };
        let action = match target {
            PopupMode::Popup => "Unpin and return to popup",
            PopupMode::Window => "Unpin and return to window",
            PopupMode::AlwaysOnTop => "Pin window on top",
        };
        div()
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
                DropdownButton::new("window-mode")
                    .ghost()
                    .small()
                    .selected(mode.is_pinned())
                    .menu_accessibility_label("Window mode")
                    .button(
                        Button::new("pin")
                            .icon(icon.small())
                            .accessibility_label(action)
                            .tooltip(action)
                            .on_click(cx.listener(move |popup, _, window, cx| {
                                popup.set_mode(target, window, cx);
                            })),
                    )
                    .dropdown_menu(move |mut menu, _, _| {
                        for (choice, label) in [
                            (PopupMode::Popup, "Popup"),
                            (PopupMode::Window, "Window"),
                            (PopupMode::AlwaysOnTop, "Always on Top"),
                        ] {
                            let popup = popup.clone();
                            menu = menu.item(
                                PopupMenuItem::new(label).checked(mode == choice).on_click(
                                    move |_, window, cx| {
                                        let _ = popup.update(cx, |popup, cx| {
                                            popup.set_mode(choice, window, cx);
                                        });
                                    },
                                ),
                            );
                        }
                        menu
                    }),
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
            .when(cfg!(not(target_os = "macos")), |toolbar| {
                toolbar.child(
                    Button::new("close")
                        .icon(IconName::Close)
                        .ghost()
                        .small()
                        .accessibility_label("Close")
                        .tooltip("Close")
                        .on_click(|_, window, _| window.remove_window()),
                )
            })
    }

    fn content(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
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
            .on_action(cx.listener(|popup, _: &OpenPopupSettings, window, cx| {
                popup.open_settings(window, cx);
            }))
            .on_action(cx.listener(|popup, _: &CopyTranslation, _, cx| {
                let settings = popup.settings.read(cx);
                let expanded_order = settings
                    .provider_ids()
                    .into_iter()
                    .filter(|&provider| settings.provider_expanded(provider));
                if let Some(value) = popup.workflow.copyable_translation(expanded_order) {
                    cx.write_to_clipboard(ClipboardItem::new_string(value.to_owned()));
                }
            }))
            .on_action(|_: &FocusNext, window, cx| window.focus_next(cx))
            .on_action(|_: &FocusPrevious, window, cx| window.focus_prev(cx))
            .child(self.toolbar(cx))
            .children(
                self.mode_warning
                    .map(|warning| Alert::warning("window-mode-warning", warning)),
            )
            .child(self.source_section(cx))
            .child(self.results_scroll(window, cx))
    }
}
