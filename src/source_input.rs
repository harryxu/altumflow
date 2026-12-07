use std::ops::Range;

use gpui::{
    Bounds, ClipboardItem, Context, CursorStyle, ElementInputHandler, EntityInputHandler,
    EventEmitter, FocusHandle, HighlightStyle, Hsla, MouseButton, Pixels, Point, ScrollHandle,
    SharedString, StyledText, TextLayout, UTF16Selection, UnderlineStyle, Window, canvas, div,
    fill, point, prelude::*, px, size,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::desktop::MAX_SOURCE_BYTES;

pub struct SourceChanged;

pub struct SourceInput {
    pub focus: FocusHandle,
    pub text: SharedString,
    anchor: usize,
    cursor: usize,
    marked: Option<Range<usize>>,
    layout: Option<TextLayout>,
    scroll: ScrollHandle,
    reveal_cursor: bool,
    dragging: bool,
    secret: bool,
    read_only: bool,
    label: &'static str,
    placeholder: &'static str,
    placeholder_color: Hsla,
    accent: Hsla,
    selection_color: Hsla,
}

impl EventEmitter<SourceChanged> for SourceInput {}

impl SourceInput {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            text: "".into(),
            anchor: 0,
            cursor: 0,
            marked: None,
            layout: None,
            scroll: ScrollHandle::new(),
            reveal_cursor: false,
            dragging: false,
            secret: false,
            read_only: false,
            label: "Source text",
            placeholder: "Enter source text",
            placeholder_color: gpui::black(),
            accent: gpui::black(),
            selection_color: gpui::black(),
        }
    }

    pub fn secret(label: &'static str, placeholder: &'static str, cx: &mut Context<Self>) -> Self {
        Self {
            secret: true,
            label,
            placeholder,
            ..Self::new(cx)
        }
    }

    pub fn translated(text: String, selection_color: Hsla, cx: &mut Context<Self>) -> Self {
        Self {
            text: text.into(),
            read_only: true,
            label: "Translated text",
            placeholder: "",
            selection_color,
            ..Self::new(cx)
        }
    }

    pub fn reset(&mut self, text: String, window: &Window, cx: &mut Context<Self>) {
        self.text = text.into();
        self.anchor = self.text.len();
        self.cursor = self.anchor;
        self.marked = None;
        self.layout = None;
        self.dragging = false;
        self.reveal_cursor = true;
        self.scroll.set_offset(point(px(0.), px(0.)));
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    pub fn set_colors(&mut self, muted: Hsla, accent: Hsla, selection: Hsla) {
        self.placeholder_color = muted;
        self.accent = accent;
        self.selection_color = selection;
    }

    pub fn is_composing(&self) -> bool {
        self.marked.is_some()
    }

    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }

    fn move_cursor(
        &mut self,
        offset: usize,
        extend: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.cursor = offset;
        if !extend {
            self.anchor = offset;
        }
        self.reveal_cursor = true;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn hit_test(&self, point: Point<Pixels>) -> usize {
        self.layout.as_ref().map_or(0, |layout| {
            let index = layout.index_for_position(point).unwrap_or_else(|edge| edge);
            self.text.floor_char_boundary(index.min(self.text.len()))
        })
    }

    fn replace_range(&mut self, range: Range<usize>, text: &str) -> usize {
        let normalized;
        let text = if self.secret {
            normalized = text.replace(['\r', '\n'], "");
            normalized.as_str()
        } else {
            text
        };
        let available = MAX_SOURCE_BYTES - (self.text.len() - range.len());
        let text = &text[..text.floor_char_boundary(text.len().min(available))];
        let mut content = self.text.to_string();
        content.replace_range(range.clone(), text);
        self.text = content.into();
        self.layout = None;
        self.cursor = range.start + text.len();
        self.anchor = self.cursor;
        self.reveal_cursor = true;
        text.len()
    }

    fn changed(&self, window: &Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus);
        cx.emit(SourceChanged);
        cx.notify();
    }

    fn previous_grapheme(&self) -> usize {
        self.text
            .grapheme_indices(true)
            .rev()
            .find(|(index, _)| *index < self.cursor)
            .map_or(0, |(index, _)| index)
    }

    fn next_grapheme(&self) -> usize {
        self.text
            .grapheme_indices(true)
            .find(|(index, _)| *index > self.cursor)
            .map_or(self.text.len(), |(index, _)| index)
    }

    fn handle_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        let modifiers = key.modifiers;
        if self.is_composing() || modifiers.alt || modifiers.platform {
            return;
        }
        let selection = self.selection();
        if modifiers.control {
            match key.key.as_str() {
                "a" => {
                    self.anchor = 0;
                    self.move_cursor(self.text.len(), true, window, cx);
                }
                "c" | "x"
                    if !self.secret && !selection.is_empty() && (key.key == "c" || !self.read_only) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        self.text[selection.clone()].to_owned(),
                    ));
                    if key.key == "x" {
                        self.replace_range(selection, "");
                        self.changed(window, cx);
                    }
                }
                "v" if !self.read_only => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.replace_range(selection, &text);
                        self.changed(window, cx);
                    }
                }
                "home" => self.move_cursor(0, modifiers.shift, window, cx),
                "end" => self.move_cursor(self.text.len(), modifiers.shift, window, cx),
                _ => return,
            }
        } else {
            match key.key.as_str() {
                "left" => {
                    let offset = if !modifiers.shift && !selection.is_empty() {
                        selection.start
                    } else {
                        self.previous_grapheme()
                    };
                    self.move_cursor(offset, modifiers.shift, window, cx);
                }
                "right" => {
                    let offset = if !modifiers.shift && !selection.is_empty() {
                        selection.end
                    } else {
                        self.next_grapheme()
                    };
                    self.move_cursor(offset, modifiers.shift, window, cx);
                }
                "up" | "down" => {
                    if let Some(layout) = &self.layout
                        && let Some(mut position) = layout.position_for_index(self.cursor)
                    {
                        let direction = if key.key == "up" { -0.5 } else { 1.5 };
                        position.y += layout.line_height() * direction;
                        self.move_cursor(self.hit_test(position), modifiers.shift, window, cx);
                    }
                }
                "home" => {
                    let offset = self.text[..self.cursor]
                        .rfind('\n')
                        .map_or(0, |index| index + 1);
                    self.move_cursor(offset, modifiers.shift, window, cx);
                }
                "end" => {
                    let offset = self.text[self.cursor..]
                        .find('\n')
                        .map_or(self.text.len(), |index| self.cursor + index);
                    self.move_cursor(offset, modifiers.shift, window, cx);
                }
                "backspace" | "delete" if !self.read_only => {
                    let range = if selection.is_empty() {
                        if key.key == "backspace" {
                            self.previous_grapheme()..self.cursor
                        } else {
                            self.cursor..self.next_grapheme()
                        }
                    } else {
                        selection
                    };
                    if !range.is_empty() {
                        self.replace_range(range, "");
                        self.changed(window, cx);
                    }
                }
                "enter" if modifiers.shift && !self.secret && !self.read_only => {
                    self.replace_range(selection, "\n");
                    self.changed(window, cx);
                }
                _ => return,
            }
        }
        cx.stop_propagation();
        window.prevent_default();
    }
}

fn byte_offset(text: &str, utf16_offset: usize) -> usize {
    let mut units = 0;
    for (byte, character) in text.char_indices() {
        units += character.len_utf16();
        if units > utf16_offset {
            return byte;
        }
    }
    text.len()
}

fn utf16_offset(text: &str, byte: usize) -> usize {
    text[..byte].encode_utf16().count()
}

impl SourceInput {
    fn from_utf16(&self, range: Range<usize>) -> Range<usize> {
        byte_offset(&self.text, range.start)..byte_offset(&self.text, range.end)
    }

    fn to_utf16(&self, range: Range<usize>) -> Range<usize> {
        utf16_offset(&self.text, range.start)..utf16_offset(&self.text, range.end)
    }
}

impl EntityInputHandler for SourceInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.from_utf16(range);
        *actual = Some(self.to_utf16(range.clone()));
        (!self.secret).then(|| self.text[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.to_utf16(self.selection()),
            reversed: self.cursor < self.anchor,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.from_utf16(range);
        self.anchor = range.start;
        self.move_cursor(range.end, true, window, cx);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.text.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.clone().map(|range| self.to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        self.changed(window, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|range| self.from_utf16(range))
            .or(self.marked.take())
            .unwrap_or_else(|| self.selection());
        self.marked = None;
        self.replace_range(range, text);
        self.changed(window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|range| self.from_utf16(range))
            .or(self.marked.take())
            .unwrap_or_else(|| self.selection());
        let start = range.start;
        let inserted = self.replace_range(range, text);
        self.marked = (inserted > 0).then_some(start..start + inserted);
        if let Some(selected) = selected {
            let inserted = &text[..inserted];
            self.anchor = start + byte_offset(inserted, selected.start);
            self.cursor = start + byte_offset(inserted, selected.end);
        }
        self.changed(window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let layout = self.layout.as_ref()?;
        let range = self.from_utf16(range);
        let start = layout.position_for_index(range.start)?;
        let end = layout.position_for_index(range.end).unwrap_or(start);
        let width = if start.y == end.y {
            (end.x - start.x).abs().max(px(1.))
        } else {
            px(1.)
        };
        Some(Bounds::new(start, size(width, layout.line_height())))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(utf16_offset(&self.text, self.hit_test(point)))
    }
}

impl Render for SourceInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = self.text.is_empty();
        let mut text = StyledText::new(if empty {
            self.placeholder.into()
        } else if self.secret {
            "*".repeat(self.text.len()).into()
        } else {
            self.text.clone()
        });
        let selection = self.selection();
        if empty {
            text = text.with_highlights([(
                0..self.placeholder.len(),
                HighlightStyle {
                    color: Some(self.placeholder_color),
                    ..Default::default()
                },
            )]);
        } else if let Some(marked) = &self.marked {
            text = text.with_highlights([(
                marked.clone(),
                HighlightStyle {
                    underline: Some(UnderlineStyle {
                        color: Some(self.accent),
                        thickness: px(1.),
                        wavy: false,
                    }),
                    ..Default::default()
                },
            )]);
        } else if !selection.is_empty() {
            text = text.with_highlights([(
                selection.clone(),
                HighlightStyle {
                    background_color: Some(self.selection_color),
                    ..Default::default()
                },
            )]);
        }
        let (height, key_context, role) = if self.read_only {
            (px(39.), "TranslatedText", gpui::accesskit::Role::Document)
        } else if self.secret {
            (px(30.), "SecretInput", gpui::accesskit::Role::TextInput)
        } else {
            (px(84.), "SourceInput", gpui::accesskit::Role::MultilineTextInput)
        };
        let entity = cx.entity();
        let layout = text.layout().clone();
        div()
            .id("source-input")
            .key_context(key_context)
            .track_focus(&self.focus)
            .role(role)
            .aria_label(self.label)
            .relative()
            .w_full()
            .when(self.read_only, |view| view.min_h(height).max_h(px(158.)))
            .when(!self.read_only, |view| view.h(height).px(px(2.)))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::handle_key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|input, event: &gpui::MouseDownEvent, window, cx| {
                    input.focus.focus(window, cx);
                    input.dragging = true;
                    input.move_cursor(
                        input.hit_test(event.position),
                        event.modifiers.shift,
                        window,
                        cx,
                    );
                }),
            )
            .on_mouse_move(
                cx.listener(|input, event: &gpui::MouseMoveEvent, window, cx| {
                    if input.dragging {
                        input.move_cursor(input.hit_test(event.position), true, window, cx);
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|input, _, _, _| input.dragging = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|input, _, _, _| input.dragging = false),
            )
            .child(div().w_full().min_h(height).child(text))
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, _, window, cx| {
                        let input = entity.read(cx);
                        let focus = input.focus.clone();
                        let selection_empty = input.selection().is_empty();
                        let caret = layout
                            .position_for_index(input.cursor)
                            .unwrap_or(layout.bounds().origin);
                        let line_height = layout.line_height();
                        let accent = input.accent;
                        if !input.read_only && focus.is_focused(window) {
                            window.handle_input(
                                &focus,
                                ElementInputHandler::new(layout.bounds(), entity.clone()),
                                cx,
                            );
                            if selection_empty {
                                window.paint_quad(fill(
                                    Bounds::new(
                                        caret + point(px(0.), px(3.)),
                                        size(px(1.5), line_height - px(6.)),
                                    ),
                                    accent,
                                ));
                            }
                        }
                        entity.update(cx, |input, _| {
                            if std::mem::take(&mut input.reveal_cursor) {
                                let bounds = input.scroll.bounds();
                                let adjustment = if caret.y < bounds.top() {
                                    bounds.top() - caret.y
                                } else if caret.y + line_height > bounds.bottom() {
                                    bounds.bottom() - caret.y - line_height
                                } else {
                                    px(0.)
                                };
                                if adjustment != px(0.) {
                                    let offset = input.scroll.offset();
                                    input
                                        .scroll
                                        .set_offset(point(offset.x, offset.y + adjustment));
                                    window.refresh();
                                }
                            }
                            input.layout = Some(layout);
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}
