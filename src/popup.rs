use std::{cell::Cell, rc::Rc, time::Instant};

use gpui::{
    AnyElement, App, Bounds, ClipboardItem, Context, CursorStyle, FocusHandle, KeyBinding,
    MouseButton, Pixels, ResizeEdge, Rgba, SharedString, Size, Task, TitlebarOptions, Window,
    WindowAppearance, WindowBounds, WindowDecorations, WindowHandle, WindowOptions, actions, div,
    prelude::*, px, rgb, size,
};

use crate::{
    desktop::{APP_ID, MAX_SOURCE_BYTES},
    translation::{PreviewBackend, TranslationBackend},
};

actions!(
    popup,
    [ClosePopup, PasteSource, TranslateSource, CopyTranslation]
);

pub type PopupSize = Rc<Cell<Size<Pixels>>>;

pub struct Popup {
    focus: FocusHandle,
    source: Option<SharedString>,
    hint: SharedString,
    translated: Option<SharedString>,
    request: Option<Task<()>>,
    first_render: Option<Instant>,
}

impl Popup {
    pub fn bind_keys(cx: &mut App) {
        cx.bind_keys([
            KeyBinding::new("escape", ClosePopup, Some("TranslationPopup")),
            KeyBinding::new("ctrl-v", PasteSource, Some("TranslationPopup")),
            KeyBinding::new("ctrl-enter", TranslateSource, Some("TranslationPopup")),
            KeyBinding::new("ctrl-shift-c", CopyTranslation, Some("TranslationPopup")),
        ]);
    }

    pub fn open(
        source: Result<Option<String>, SharedString>,
        dimensions: PopupSize,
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
                    let focus = cx.focus_handle();
                    focus.focus(window, cx);
                    cx.observe_window_bounds(window, move |_, window, _| {
                        dimensions.set(window.viewport_size());
                    })
                    .detach();
                    cx.observe_window_appearance(window, |_, _, cx| cx.notify())
                        .detach();
                    if dismiss_on_focus_loss {
                        let mut has_focused = window.is_window_active();
                        cx.observe_window_activation(window, move |_, window, _| {
                            if window.is_window_active() {
                                has_focused = true;
                            } else if has_focused {
                                window.remove_window();
                            }
                        })
                        .detach();
                    }
                    let mut popup = Self {
                        focus,
                        source: None,
                        translated: None,
                        hint: "".into(),
                        request: None,
                        first_render: None,
                    };
                    popup.replace(source, started, cx);
                    popup
                })
            },
        )
    }

    pub fn replace(
        &mut self,
        source: Result<Option<String>, SharedString>,
        started: Instant,
        cx: &mut Context<Self>,
    ) {
        self.request = None;
        self.translated = None;
        self.first_render = Some(started);
        let (source, hint) = match source {
            Ok(source) => (
                source.map(SharedString::from),
                "Copy text in another app, reopen Altumflow, then paste it here.".into(),
            ),
            Err(message) => (None, message),
        };
        self.source = source;
        self.hint = hint;
        if self.source.is_some() {
            self.translate(cx);
        }
        cx.notify();
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        let source = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .filter(|text| !text.trim().is_empty() && text.len() <= MAX_SOURCE_BYTES);
        if let Some(source) = source {
            self.request = None;
            self.translated = None;
            self.source = Some(source.into());
        } else {
            self.hint = "Copy a short text passage, then paste it here.".into();
        }
        cx.notify();
    }

    fn translate(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.source.clone() else {
            return;
        };
        self.translated = None;
        // Dropping a request task cancels its delivery when the source changes.
        self.request = Some(cx.spawn(async move |popup, cx| {
            let translation = PreviewBackend.translate(&source, "es").await;
            let _ = popup.update(cx, |popup, cx| {
                popup.translated = Some(translation.text.into());
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn copy(&self, cx: &mut App) {
        if let Some(text) = &self.translated {
            cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        }
    }
}

impl Render for Popup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(started) = self.first_render.take() {
            if std::env::var_os("ALTUMFLOW_TRACE").is_some() {
                // This mark precedes GPU presentation and is useful for local diagnosis.
                eprintln!(
                    "popup-render-start-ms={:.2}",
                    started.elapsed().as_secs_f64() * 1000.
                );
            }
        }

        let color = Colors::for_appearance(window.appearance());
        let result = self.translated.clone().unwrap_or_else(|| {
            if self.request.is_some() {
                "Translating…".into()
            } else {
                "".into()
            }
        });

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .flex_none()
            .h(px(48.))
            .px(px(18.))
            .border_b_1()
            .border_color(color.line)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Altumflow"),
            )
            .child(
                control("close", "Close", color)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(|_, window, _| window.remove_window()),
            );

        let source = div()
            .id("source-section")
            .overflow_y_scroll()
            .min_h(px(0.))
            .flex_1()
            .px(px(20.))
            .py(px(15.))
            .child(heading("Source text", color))
            .child(if let Some(source) = &self.source {
                div().mt(px(7.)).child(source.clone())
            } else {
                div()
                    .mt(px(7.))
                    .text_color(color.muted)
                    .child(self.hint.clone())
            });

        let translation = div()
            .id("translation-section")
            .overflow_y_scroll()
            .min_h(px(0.))
            .flex_1()
            .px(px(20.))
            .py(px(15.))
            .border_t_1()
            .border_color(color.line)
            .child(heading("Spanish · Preview", color))
            .child(
                div()
                    .mt(px(7.))
                    .text_color(if self.translated.is_some() {
                        color.text
                    } else {
                        color.muted
                    })
                    .child(result),
            );

        let mut footer = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .h(px(50.))
            .px(px(16.))
            .border_t_1()
            .border_color(color.line)
            .child(
                control("paste", "Paste source", color)
                    .on_click(cx.listener(|popup, _, _, cx| popup.paste(cx))),
            );
        if self.source.is_some() && self.request.is_none() {
            footer = footer.child(
                control("translate", "Translate", color)
                    .on_click(cx.listener(|popup, _, _, cx| popup.translate(cx))),
            );
        }
        if self.translated.is_some() {
            footer = footer.child(
                control("copy", "Copy translation", color)
                    .on_click(cx.listener(|popup, _, _, cx| popup.copy(cx))),
            );
        }

        div()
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
            .track_focus(&self.focus)
            .on_action(|_: &ClosePopup, window, _| window.remove_window())
            .on_action(cx.listener(|popup, _: &PasteSource, _, cx| popup.paste(cx)))
            .on_action(cx.listener(|popup, _: &TranslateSource, _, cx| {
                if popup.request.is_none() {
                    popup.translate(cx);
                }
            }))
            .on_action(cx.listener(|popup, _: &CopyTranslation, _, cx| popup.copy(cx)))
            .child(header)
            .child(source)
            .child(translation)
            .child(footer)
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

fn heading(label: &'static str, color: Colors) -> AnyElement {
    div()
        .text_size(px(13.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(color.muted)
        .child(label)
        .into_any_element()
}

fn control(id: &'static str, label: &'static str, color: Colors) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .px(px(9.))
        .py(px(3.))
        .rounded(px(4.))
        .cursor_pointer()
        .text_size(px(13.))
        .text_color(color.text)
        .hover(move |style| style.bg(color.hover))
        .child(label)
}

#[derive(Clone, Copy)]
struct Colors {
    base: Rgba,
    text: Rgba,
    muted: Rgba,
    line: Rgba,
    hover: Rgba,
}

impl Colors {
    fn for_appearance(appearance: WindowAppearance) -> Self {
        if matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ) {
            Self {
                base: rgb(0x20262b),
                text: rgb(0xf2f5f4),
                muted: rgb(0xaebfc3),
                line: rgb(0x435057),
                hover: rgb(0x314148),
            }
        } else {
            Self {
                base: rgb(0xf7f8f7),
                text: rgb(0x1e2a2a),
                muted: rgb(0x465d60),
                line: rgb(0xd1dddb),
                hover: rgb(0xe3eeeb),
            }
        }
    }
}
