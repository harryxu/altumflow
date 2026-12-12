use std::{path::Path, sync::Arc};

use gpui::{
    App, Context, Entity, FocusHandle, FontWeight, KeyDownEvent, Pixels,
    base::Selectable,
    component::{
        ActiveTheme, IconName, Sizable,
        alert::Alert,
        button::{Button, ButtonGroup, ButtonVariants},
        group_box::{GroupBox, GroupBoxVariants},
    },
    div,
    prelude::*,
    px,
};

use crate::desktop::shortcut::{GlobalShortcut, GlobalShortcutHost, ShortcutModifiers};

use super::{matches_query, preferences::ConfigFile};

const DEFAULT_FONT_SIZE: u16 = 20;
const FONT_SIZES: [(u16, &str); 4] = [(16, "16 px"), (20, "20 px"), (24, "24 px"), (28, "28 px")];

const FONT_SIZE_KEYWORDS: &[&str] = &[
    "General",
    "Appearance",
    "Font size",
    "Applies to source and translated text.",
    "text",
    "16 px",
    "20 px",
    "24 px",
    "28 px",
];

const SHORTCUT_KEYWORDS: &[&str] = &[
    "General",
    "Global shortcuts",
    "Shortcut",
    "Hotkey",
    "Selection translation",
    "Translate selection",
    "Translate selected text in any app.",
];

const CONFIG_FOLDER_KEYWORDS: &[&str] = &[
    "General",
    "Configuration",
    "Configuration folder",
    "Open configuration folder",
    "Open the directory where Altumflow stores its configuration files.",
    "config",
    "directory",
    "files",
];

pub(super) struct GeneralSettings {
    font_size: u16,
    file: ConfigFile,
    shortcut_host: Arc<dyn GlobalShortcutHost>,
    translate_selection: Option<GlobalShortcut>,
    recording_shortcut: bool,
    recorder_focus: FocusHandle,
    shortcut_error: Option<String>,
    shortcut_save_failed: bool,
    save_failed: bool,
    open_directory_failed: bool,
}

impl GeneralSettings {
    pub(super) fn load(
        file: ConfigFile,
        shortcut_host: Arc<dyn GlobalShortcutHost>,
        cx: &mut Context<Self>,
    ) -> Self {
        let saved = file.load();
        let font_size = saved["appearance"]["font_size"]
            .as_u64()
            .and_then(|size| u16::try_from(size).ok())
            .filter(|size| FONT_SIZES.iter().any(|(option, _)| option == size))
            .unwrap_or(DEFAULT_FONT_SIZE);
        let translate_selection = load_translate_selection_shortcut(&saved);
        Self {
            font_size,
            file,
            shortcut_host,
            translate_selection,
            recording_shortcut: false,
            recorder_focus: cx.focus_handle(),
            shortcut_error: None,
            shortcut_save_failed: false,
            save_failed: false,
            open_directory_failed: false,
        }
    }

    pub(super) fn font_size(&self) -> Pixels {
        px(f32::from(self.font_size))
    }

    pub(super) fn translate_selection_shortcut(&self) -> Option<GlobalShortcut> {
        self.translate_selection
    }

    #[cfg(test)]
    pub(super) fn shortcut_error(&self) -> Option<&str> {
        self.shortcut_error.as_deref()
    }

    pub(super) fn is_recording_shortcut(&self) -> bool {
        self.recording_shortcut
    }

    pub(super) fn cancel_recording_shortcut(&mut self, cx: &mut Context<Self>) {
        if self.recording_shortcut {
            self.recording_shortcut = false;
            self.shortcut_host.set_paused(false);
            cx.notify();
        }
    }

    fn start_recording_shortcut(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        self.shortcut_error = None;
        if !self.recording_shortcut {
            self.recording_shortcut = true;
            self.shortcut_host.set_paused(true);
        }
        self.recorder_focus.focus(window, cx);
        cx.notify();
    }

    fn handle_shortcut_key_down(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        if !self.recording_shortcut {
            return;
        }
        if event.keystroke.key == "escape" {
            self.cancel_recording_shortcut(cx);
            cx.stop_propagation();
            return;
        }
        let Some(shortcut) = GlobalShortcut::from_keystroke(&event.keystroke) else {
            return;
        };
        cx.stop_propagation();
        self.apply_shortcut(Some(shortcut), cx);
    }

    fn clear_shortcut(&mut self, cx: &mut Context<Self>) {
        self.apply_shortcut(None, cx);
    }

    fn apply_shortcut(&mut self, shortcut: Option<GlobalShortcut>, cx: &mut Context<Self>) {
        let was_recording = self.recording_shortcut;
        self.recording_shortcut = false;
        if was_recording {
            self.shortcut_host.set_paused(false);
        }
        match self.shortcut_host.set_translate_selection(shortcut) {
            Ok(()) => {
                self.translate_selection = shortcut;
                self.shortcut_error = None;
                let value = match shortcut {
                    Some(shortcut) => serde_json::Value::String(shortcut.to_config_string()),
                    None => serde_json::Value::Null,
                };
                self.shortcut_save_failed = self
                    .file
                    .save_section(
                        &["macos", "shortcuts"],
                        serde_json::json!({ "translate_selection": value }),
                    )
                    .is_err();
            }
            Err(error) => {
                self.shortcut_error = Some(error.to_string());
            }
        }
        cx.notify();
    }

    fn select_font_size(&mut self, font_size: u16, cx: &mut Context<Self>) {
        if self.font_size == font_size && !self.save_failed {
            return;
        }
        self.font_size = font_size;
        self.save_failed = self
            .file
            .save_section(
                &["appearance"],
                serde_json::json!({"font_size": self.font_size}),
            )
            .is_err();
        cx.notify();
    }

    fn open_config_directory(&mut self, cx: &mut Context<Self>) {
        let directory = self.file.directory().map(Path::to_path_buf);
        let open = cx.background_executor().spawn(async move {
            directory.is_some_and(|directory| {
                crate::desktop::open_directory(&directory).unwrap_or(false)
            })
        });
        cx.spawn(async move |settings, cx| {
            let opened = open.await;
            let _ = settings.update(cx, |settings, cx| {
                settings.open_directory_failed = !opened;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn has_match(query: &str) -> bool {
        Self::matches_font_size(query)
            || Self::matches_config_folder(query)
            || Self::matches_shortcuts(query)
    }

    fn matches_font_size(query: &str) -> bool {
        matches_query(query, FONT_SIZE_KEYWORDS)
    }

    fn matches_shortcuts(query: &str) -> bool {
        matches_query(query, SHORTCUT_KEYWORDS)
    }

    fn matches_config_folder(query: &str) -> bool {
        matches_query(query, CONFIG_FOLDER_KEYWORDS)
    }

    pub(super) fn render_config_button(entity: &Entity<Self>) -> impl IntoElement + use<> {
        let entity = entity.clone();
        Button::new("open-config-directory")
            .outline()
            .small()
            .label("Open configuration folder")
            .on_click(move |_, _, cx| {
                entity.update(cx, |settings, cx| {
                    settings.open_config_directory(cx);
                });
            })
    }

    pub(super) fn render_panel(
        entity: &Entity<Self>,
        query: &str,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let state = entity.read(cx);
        let size = state.font_size;
        let save_failed = state.save_failed;
        let open_directory_failed = state.open_directory_failed;
        let supports_shortcuts = state.shortcut_host.supports_in_app_binding();
        let shortcut = state.translate_selection;
        let recording_shortcut = state.recording_shortcut;
        let recorder_focus = state.recorder_focus.clone();
        let shortcut_error = state.shortcut_error.clone();
        let shortcut_save_failed = state.shortcut_save_failed;
        let show_font_size = Self::matches_font_size(query);
        let show_shortcuts = supports_shortcuts && Self::matches_shortcuts(query);

        div()
            .id("general-settings")
            .flex()
            .flex_col()
            .gap(px(20.))
            .when(open_directory_failed, |panel| {
                panel.child(Alert::warning(
                    "config-directory-open",
                    "Could not open the configuration folder.",
                ))
            })
            .when(show_shortcuts, |panel| {
                let entity_for_record = entity.clone();
                let entity_for_key = entity.clone();
                let entity_for_clear = entity.clone();
                let modifiers = shortcut.map(|s| s.modifiers).unwrap_or_default();
                let key_label = shortcut.map(GlobalShortcut::key_label);
                let border_color = if recording_shortcut {
                    theme.ring
                } else {
                    theme.border
                };
                panel.child(
                    GroupBox::new()
                        .id("general-shortcuts")
                        .outline()
                        .title("Global shortcuts")
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(10.))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(16.))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w(px(0.))
                                                .flex()
                                                .flex_col()
                                                .gap(px(2.))
                                                .child(
                                                    div()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .child("Selection translation"),
                                                )
                                                .child(
                                                    div()
                                                        .text_color(muted)
                                                        .child("Translate selected text in any app."),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .track_focus(&recorder_focus)
                                                .flex_shrink_0()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.))
                                                .on_key_down(move |event: &KeyDownEvent, _, cx| {
                                                    entity_for_key.update(cx, |settings, cx| {
                                                        settings
                                                            .handle_shortcut_key_down(event, cx);
                                                    });
                                                })
                                                .child(
                                                    Button::new(
                                                        "shortcut-recorder-translate-selection",
                                                    )
                                                    .outline()
                                                    .small()
                                                    .accessibility_label(
                                                        "Selection translation shortcut",
                                                    )
                                                    .border_color(border_color)
                                                    .on_click(move |_, window, cx| {
                                                        entity_for_record.update(
                                                            cx,
                                                            |settings, cx| {
                                                                settings.start_recording_shortcut(
                                                                    window, cx,
                                                                );
                                                            },
                                                        );
                                                    })
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(6.))
                                                            .px(px(4.))
                                                            .child(render_modifier_glyphs(
                                                                modifiers,
                                                                theme.primary,
                                                                muted.opacity(0.45),
                                                            ))
                                                            .when_some(key_label, |pill, label| {
                                                                pill.child(
                                                                    div()
                                                                        .font_weight(
                                                                            FontWeight::SEMIBOLD,
                                                                        )
                                                                        .text_color(theme.primary)
                                                                        .child(label),
                                                                )
                                                            }),
                                                    ),
                                                )
                                                .when(shortcut.is_some(), |row| {
                                                    row.child(
                                                        Button::new(
                                                            "shortcut-clear-translate-selection",
                                                        )
                                                        .icon(IconName::Close)
                                                        .ghost()
                                                        .xsmall()
                                                        .accessibility_label("Clear shortcut")
                                                        .tooltip("Clear shortcut")
                                                        .on_click(move |_, _, cx| {
                                                            entity_for_clear.update(
                                                                cx,
                                                                |settings, cx| {
                                                                    settings.clear_shortcut(cx);
                                                                },
                                                            );
                                                        }),
                                                    )
                                                }),
                                        ),
                                )
                                .when(recording_shortcut, |group| {
                                    group.child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(theme.primary)
                                            .child("Press shortcut keys… (Esc to cancel)"),
                                    )
                                })
                                .when_some(shortcut_error, |group, message| {
                                    group.child(Alert::warning("shortcut-register-error", message))
                                })
                                .when(shortcut_save_failed, |group| {
                                    group.child(Alert::warning(
                                        "shortcut-save-error",
                                        "The shortcut is active for this session. Could not save it for next time.",
                                    ))
                                }),
                        ),
                )
            })
            .when(show_font_size, |panel| {
                let entity = entity.clone();
                panel.child(
                    GroupBox::new()
                        .id("general-appearance")
                        .outline()
                        .title("Appearance")
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .child(div().font_weight(FontWeight::SEMIBOLD).child("Font size"))
                                .child(
                                    div()
                                        .text_color(muted)
                                        .child("Applies to source and translated text."),
                                )
                                .child(
                                    ButtonGroup::new("font-sizes")
                                        .small()
                                        .children(FONT_SIZES.map(|(option, label)| {
                                            Button::new(("font-size", usize::from(option)))
                                                .label(label)
                                                .accessibility_label(format!("Font size {label}"))
                                                .selected(size == option)
                                        }))
                                        .on_click(move |indices: &Vec<usize>, _, cx| {
                                            if let Some(&index) = indices.first() {
                                                entity.update(cx, |settings, cx| {
                                                    settings
                                                        .select_font_size(FONT_SIZES[index].0, cx);
                                                });
                                            }
                                        }),
                                )
                                .when(save_failed, |group| {
                                    group.child(Alert::warning(
                                        "font-size-save",
                                        "The font size is active for this session. Could not save it for next time.",
                                    ))
                                }),
                        ),
                )
            })
    }
}

fn render_modifier_glyphs(
    modifiers: ShortcutModifiers,
    active: gpui::Hsla,
    inactive: gpui::Hsla,
) -> impl IntoElement {
    let glyphs = [
        ("⌃", modifiers.control),
        ("⌥", modifiers.alt),
        ("⇧", modifiers.shift),
        ("⌘", modifiers.meta),
    ];
    div()
        .flex()
        .items_center()
        .gap(px(4.))
        .children(glyphs.into_iter().map(move |(glyph, is_active)| {
            div()
                .font_weight(FontWeight::MEDIUM)
                .text_color(if is_active { active } else { inactive })
                .child(glyph)
        }))
}

fn load_translate_selection_shortcut(saved: &serde_json::Value) -> Option<GlobalShortcut> {
    let shortcuts = saved.get("macos").and_then(|macos| macos.get("shortcuts"));
    match shortcuts.and_then(|map| map.get("translate_selection")) {
        None => Some(GlobalShortcut::default_macos()),
        Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(text)) if text.trim().is_empty() => None,
        Some(serde_json::Value::String(text)) => {
            GlobalShortcut::parse(text).or(Some(GlobalShortcut::default_macos()))
        }
        Some(_) => Some(GlobalShortcut::default_macos()),
    }
}
