use std::{path::Path, sync::Arc};

use gpui::{
    App, Context, Entity, FocusHandle, FontWeight, KeyDownEvent, Pixels, WindowAppearance,
    base::Selectable,
    component::{
        ActiveTheme, IconName, Sizable, ThemeMode,
        alert::Alert,
        button::{Button, ButtonGroup, ButtonVariants},
        checkbox::Checkbox,
        group_box::{GroupBox, GroupBoxVariants},
        slider::{Slider, SliderEvent, SliderState},
    },
    div,
    prelude::*,
    px,
};

use crate::{
    desktop::{
        AutostartHost,
        shortcut::{
            GlobalShortcut, GlobalShortcutAction, GlobalShortcutHost, ShortcutModifiers,
        },
    },
    ui::apply_theme_mode,
};

use super::{matches_query, preferences::ConfigFile};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemePreference {
    const ALL: [(Self, &'static str); 3] = [
        (Self::System, "System"),
        (Self::Light, "Light"),
        (Self::Dark, "Dark"),
    ];

    pub(crate) fn as_config_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    fn button_id(self) -> &'static str {
        match self {
            Self::System => "ui-theme-system",
            Self::Light => "ui-theme-light",
            Self::Dark => "ui-theme-dark",
        }
    }

    fn from_config_str(value: &str) -> Option<Self> {
        match value {
            "system" => Some(Self::System),
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }

    pub fn resolve_mode(self, system: WindowAppearance) -> ThemeMode {
        match self {
            Self::System => ThemeMode::from(system),
            Self::Light => ThemeMode::Light,
            Self::Dark => ThemeMode::Dark,
        }
    }
}

const MIN_FONT_SIZE: u16 = 16;
const MAX_FONT_SIZE: u16 = 32;
const DEFAULT_FONT_SIZE: u16 = 20;

fn clamp_font_size(value: f32) -> u16 {
    (value.round() as u16).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)
}

const THEME_KEYWORDS: &[&str] = &[
    "General",
    "Appearance",
    "Theme",
    "Color",
    "System",
    "Light",
    "Dark",
    "Follow system",
    "Choose how Altumflow looks across windows.",
];

const FONT_SIZE_KEYWORDS: &[&str] = &[
    "General",
    "Appearance",
    "Font size",
    "Applies to source and translated text.",
    "text",
    "16 px",
    "20 px",
    "32 px",
];

const STARTUP_KEYWORDS: &[&str] = &[
    "General",
    "System",
    "Startup",
    "Launch at login",
    "Start at login",
    "Autostart",
    "Auto start",
    "Boot",
    "Start Altumflow automatically when you sign in.",
];

const TRAY_ICON_KEYWORDS: &[&str] = &[
    "General",
    "System",
    "System tray",
    "Tray",
    "Tray icon",
    "Menu bar",
    "Show icon in system tray",
    "Display the Altumflow icon in the system tray for quick access.",
];

const SHORTCUT_KEYWORDS: &[&str] = &[
    "General",
    "Global shortcuts",
    "Shortcut",
    "Hotkey",
    "Selection translation",
    "Translate selection",
    "Translate selected text in any app.",
    "Open translation",
    "Open the translation popup with an empty source field.",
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
    theme: ThemePreference,
    font_size: u16,
    font_size_slider: Entity<SliderState>,
    file: ConfigFile,
    shortcut_host: Arc<dyn GlobalShortcutHost>,
    autostart_host: Arc<dyn AutostartHost>,
    launch_at_login: bool,
    autostart_error: Option<String>,
    show_tray_icon: bool,
    tray_icon_save_failed: bool,
    translate_selection: Option<GlobalShortcut>,
    translate: Option<GlobalShortcut>,
    recording_shortcut: Option<GlobalShortcutAction>,
    recorder_focus: FocusHandle,
    shortcut_error: Option<String>,
    shortcut_save_failed: bool,
    theme_save_failed: bool,
    save_failed: bool,
    open_directory_failed: bool,
}

impl GeneralSettings {
    pub(super) fn load(
        file: ConfigFile,
        shortcut_host: Arc<dyn GlobalShortcutHost>,
        autostart_host: Arc<dyn AutostartHost>,
        cx: &mut Context<Self>,
    ) -> Self {
        let saved = file.load();
        let theme = saved["appearance"]["theme"]
            .as_str()
            .and_then(ThemePreference::from_config_str)
            .unwrap_or_default();
        let font_size = saved["appearance"]["font_size"]
            .as_u64()
            .and_then(|size| u16::try_from(size).ok())
            .filter(|size| (MIN_FONT_SIZE..=MAX_FONT_SIZE).contains(size))
            .unwrap_or(DEFAULT_FONT_SIZE);
        let font_size_slider = cx.new(|_| {
            SliderState::new()
                .min(f32::from(MIN_FONT_SIZE))
                .max(f32::from(MAX_FONT_SIZE))
                .step(1.0)
                .default_value(f32::from(font_size))
        });
        cx.subscribe(
            &font_size_slider,
            |settings: &mut Self, _, event: &SliderEvent, cx| match event {
                SliderEvent::Change(value) => {
                    settings.preview_font_size(clamp_font_size(value.end()), cx);
                }
                SliderEvent::Release(value) => {
                    settings.commit_font_size(clamp_font_size(value.end()), cx);
                }
            },
        )
        .detach();
        let launch_at_login = autostart_host.is_enabled();
        let show_tray_icon = saved["appearance"]["show_tray_icon"]
            .as_bool()
            .unwrap_or(true);
        let translate_selection = load_shortcut(
            &saved,
            GlobalShortcutAction::TranslateSelection,
            Some(GlobalShortcut::default_macos()),
        );
        let translate = load_shortcut(&saved, GlobalShortcutAction::Translate, None);
        Self {
            theme,
            font_size,
            font_size_slider,
            file,
            shortcut_host,
            autostart_host,
            launch_at_login,
            autostart_error: None,
            show_tray_icon,
            tray_icon_save_failed: false,
            translate_selection,
            translate,
            recording_shortcut: None,
            recorder_focus: cx.focus_handle(),
            shortcut_error: None,
            shortcut_save_failed: false,
            theme_save_failed: false,
            save_failed: false,
            open_directory_failed: false,
        }
    }

    #[cfg(test)]
    pub(super) fn launch_at_login(&self) -> bool {
        self.launch_at_login
    }

    #[cfg(test)]
    pub(super) fn autostart_error(&self) -> Option<&str> {
        self.autostart_error.as_deref()
    }

    pub(super) fn show_tray_icon(&self) -> bool {
        self.show_tray_icon
    }

    pub(super) fn theme(&self) -> ThemePreference {
        self.theme
    }

    pub(super) fn font_size(&self) -> Pixels {
        px(f32::from(self.font_size))
    }

    #[cfg(test)]
    pub(super) fn font_size_slider_id(&self) -> gpui::EntityId {
        self.font_size_slider.entity_id()
    }

    pub(super) fn shortcut(&self, action: GlobalShortcutAction) -> Option<GlobalShortcut> {
        match action {
            GlobalShortcutAction::TranslateSelection => self.translate_selection,
            GlobalShortcutAction::Translate => self.translate,
        }
    }

    pub(super) fn global_shortcuts(&self) -> [(GlobalShortcutAction, Option<GlobalShortcut>); 2] {
        GlobalShortcutAction::ALL.map(|action| (action, self.shortcut(action)))
    }

    #[cfg(test)]
    pub(super) fn shortcut_error(&self) -> Option<&str> {
        self.shortcut_error.as_deref()
    }

    pub(super) fn is_recording_shortcut(&self) -> bool {
        self.recording_shortcut.is_some()
    }

    pub(super) fn cancel_recording_shortcut(&mut self, cx: &mut Context<Self>) {
        if self.recording_shortcut.take().is_some() {
            self.shortcut_host.set_paused(false);
            cx.notify();
        }
    }

    fn start_recording_shortcut(
        &mut self,
        action: GlobalShortcutAction,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.shortcut_error = None;
        if self.recording_shortcut.is_none() {
            self.shortcut_host.set_paused(true);
        }
        self.recording_shortcut = Some(action);
        self.recorder_focus.focus(window, cx);
        cx.notify();
    }

    fn handle_shortcut_key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(action) = self.recording_shortcut else {
            return;
        };
        if event.keystroke.key == "escape" {
            self.cancel_recording_shortcut(cx);
            cx.stop_propagation();
            return;
        }
        let Some(shortcut) = GlobalShortcut::from_keystroke(&event.keystroke) else {
            return;
        };
        cx.stop_propagation();
        self.apply_shortcut(action, Some(shortcut), cx);
    }

    fn clear_shortcut(&mut self, action: GlobalShortcutAction, cx: &mut Context<Self>) {
        self.apply_shortcut(action, None, cx);
    }

    fn apply_shortcut(
        &mut self,
        action: GlobalShortcutAction,
        shortcut: Option<GlobalShortcut>,
        cx: &mut Context<Self>,
    ) {
        let was_recording = self.recording_shortcut.take().is_some();
        if was_recording {
            self.shortcut_host.set_paused(false);
        }
        if let Some(candidate) = shortcut {
            let other = match action {
                GlobalShortcutAction::TranslateSelection => self.translate,
                GlobalShortcutAction::Translate => self.translate_selection,
            };
            if other == Some(candidate) {
                self.shortcut_error =
                    Some("This shortcut is already assigned to another Altumflow action.".into());
                cx.notify();
                return;
            }
        }
        match self.shortcut_host.set_shortcut(action, shortcut) {
            Ok(()) => {
                match action {
                    GlobalShortcutAction::TranslateSelection => {
                        self.translate_selection = shortcut
                    }
                    GlobalShortcutAction::Translate => self.translate = shortcut,
                }
                self.shortcut_error = None;
                let value = match shortcut {
                    Some(shortcut) => serde_json::Value::String(shortcut.to_config_string()),
                    None => serde_json::Value::Null,
                };
                self.shortcut_save_failed = self
                    .file
                    .save_section(
                        &["macos", "shortcuts"],
                        serde_json::json!({ action.config_key(): value }),
                    )
                    .is_err();
            }
            Err(error) => {
                self.shortcut_error = Some(error.to_string());
            }
        }
        cx.notify();
    }

    fn set_launch_at_login(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.launch_at_login == enabled && self.autostart_error.is_none() {
            return;
        }
        match self.autostart_host.set_enabled(enabled) {
            Ok(()) => {
                self.launch_at_login = enabled;
                self.autostart_error = None;
            }
            Err(error) => {
                self.autostart_error = Some(error.to_string());
            }
        }
        cx.notify();
    }

    fn set_show_tray_icon(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.show_tray_icon == visible && !self.tray_icon_save_failed {
            return;
        }
        self.show_tray_icon = visible;
        crate::desktop::set_tray_visible(visible, cx);
        self.tray_icon_save_failed = self
            .file
            .save_section(
                &["appearance"],
                serde_json::json!({ "show_tray_icon": self.show_tray_icon }),
            )
            .is_err();
        cx.notify();
    }

    fn select_theme(
        &mut self,
        theme: ThemePreference,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.theme == theme && !self.theme_save_failed {
            return;
        }
        self.theme = theme;
        self.theme_save_failed = self
            .file
            .save_section(
                &["appearance"],
                serde_json::json!({"theme": self.theme.as_config_str()}),
            )
            .is_err();
        let mode = self.theme.resolve_mode(window.appearance());
        apply_theme_mode(mode, Some(window), cx);
        cx.notify();
    }

    fn preview_font_size(&mut self, font_size: u16, cx: &mut Context<Self>) {
        if self.font_size == font_size {
            return;
        }
        self.font_size = font_size;
        cx.notify();
    }

    fn commit_font_size(&mut self, font_size: u16, cx: &mut Context<Self>) {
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
        Self::matches_startup(query)
            || Self::matches_tray_icon(query)
            || Self::matches_theme(query)
            || Self::matches_font_size(query)
            || Self::matches_config_folder(query)
            || Self::matches_shortcuts(query)
    }

    fn matches_startup(query: &str) -> bool {
        matches_query(query, STARTUP_KEYWORDS)
    }

    fn matches_tray_icon(query: &str) -> bool {
        matches_query(query, TRAY_ICON_KEYWORDS)
    }

    fn matches_theme(query: &str) -> bool {
        matches_query(query, THEME_KEYWORDS)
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
        let launch_at_login = state.launch_at_login;
        let autostart_error = state.autostart_error.clone();
        let show_tray_icon = state.show_tray_icon;
        let tray_icon_save_failed = state.tray_icon_save_failed;
        let theme_preference = state.theme;
        let size = state.font_size;
        let font_size_slider = state.font_size_slider.clone();
        let theme_save_failed = state.theme_save_failed;
        let save_failed = state.save_failed;
        let open_directory_failed = state.open_directory_failed;
        let supports_shortcuts = state.shortcut_host.supports_in_app_binding();
        let translate_selection = state.translate_selection;
        let translate = state.translate;
        let recording_shortcut = state.recording_shortcut;
        let recorder_focus = state.recorder_focus.clone();
        let shortcut_error = state.shortcut_error.clone();
        let shortcut_save_failed = state.shortcut_save_failed;
        let show_startup = Self::matches_startup(query);
        let show_tray = Self::matches_tray_icon(query);
        let show_system = show_startup || show_tray;
        let show_theme = Self::matches_theme(query);
        let show_font_size = Self::matches_font_size(query);
        let show_appearance = show_theme || show_font_size;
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
                let entity_for_key = entity.clone();
                panel.child(
                    GroupBox::new()
                        .id("general-shortcuts")
                        .outline()
                        .title("Global shortcuts")
                        .child(
                            div()
                                .track_focus(&recorder_focus)
                                .flex()
                                .flex_col()
                                .gap(px(14.))
                                .on_key_down(move |event: &KeyDownEvent, _, cx| {
                                    entity_for_key.update(cx, |settings, cx| {
                                        settings.handle_shortcut_key_down(event, cx);
                                    });
                                })
                                .child(render_shortcut_row(
                                    entity,
                                    GlobalShortcutAction::TranslateSelection,
                                    "Selection translation",
                                    "Translate selected text in any app.",
                                    "shortcut-recorder-translate-selection",
                                    "shortcut-clear-translate-selection",
                                    "Selection translation shortcut",
                                    translate_selection,
                                    recording_shortcut
                                        == Some(GlobalShortcutAction::TranslateSelection),
                                    cx,
                                ))
                                .child(render_shortcut_row(
                                    entity,
                                    GlobalShortcutAction::Translate,
                                    "Open translation",
                                    "Open the translation popup with an empty source field.",
                                    "shortcut-recorder-translate",
                                    "shortcut-clear-translate",
                                    "Open translation shortcut",
                                    translate,
                                    recording_shortcut == Some(GlobalShortcutAction::Translate),
                                    cx,
                                ))
                                .when(recording_shortcut.is_some(), |group| {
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
            .when(show_appearance, |panel| {
                let entity_for_theme = entity.clone();
                panel.child(
                    GroupBox::new()
                        .id("general-appearance")
                        .outline()
                        .title("Appearance")
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(16.))
                                .when(show_theme, |appearance| {
                                    appearance.child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(8.))
                                            .child(
                                                div()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child("Theme"),
                                            )
                                            .child(
                                                div()
                                                    .text_color(muted)
                                                    .child("Choose how Altumflow looks across windows."),
                                            )
                                            .child(
                                                ButtonGroup::new("ui-themes")
                                                    .small()
                                                    .children(ThemePreference::ALL.map(
                                                        |(option, label)| {
                                                            Button::new(option.button_id())
                                                                .label(label)
                                                                .accessibility_label(format!(
                                                                    "Theme {label}"
                                                                ))
                                                                .selected(theme_preference == option)
                                                        },
                                                    ))
                                                    .on_click(
                                                        move |indices: &Vec<usize>, window, cx| {
                                                            if let Some(&index) = indices.first() {
                                                                entity_for_theme.update(
                                                                    cx,
                                                                    |settings, cx| {
                                                                        settings.select_theme(
                                                                            ThemePreference::ALL
                                                                                [index]
                                                                                .0,
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    },
                                                                );
                                                            }
                                                        },
                                                    ),
                                            )
                                            .when(theme_save_failed, |group| {
                                                group.child(Alert::warning(
                                                    "theme-save",
                                                    "The theme is active for this session. Could not save it for next time.",
                                                ))
                                            }),
                                    )
                                })
                                .when(show_font_size, |appearance| {
                                    appearance.child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(8.))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        div()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .child("Font size"),
                                                    )
                                                    .child(
                                                        div()
                                                            .id("font-size-value")
                                                            .text_color(muted)
                                                            .child(format!("{size} px")),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_color(muted)
                                                    .child("Applies to source and translated text."),
                                            )
                                            .child(
                                                div()
                                                    .id("font-size-slider")
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(10.))
                                                    .child(
                                                        div()
                                                            .text_size(px(12.))
                                                            .text_color(muted)
                                                            .child(format!("{MIN_FONT_SIZE} px")),
                                                    )
                                                    .child(
                                                        div().flex_1().child(
                                                            Slider::new(&font_size_slider)
                                                                .accessibility_label("Font size"),
                                                        ),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(12.))
                                                            .text_color(muted)
                                                            .child(format!("{MAX_FONT_SIZE} px")),
                                                    ),
                                            )
                                            .when(save_failed, |group| {
                                                group.child(Alert::warning(
                                                    "font-size-save",
                                                    "The font size is active for this session. Could not save it for next time.",
                                                ))
                                            }),
                                    )
                                }),
                        ),
                )
            })
            .when(show_system, |panel| {
                let entity_for_startup = entity.clone();
                let entity_for_tray = entity.clone();
                panel.child(
                    GroupBox::new()
                        .id("general-system")
                        .outline()
                        .title("System")
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(14.))
                                .when(show_startup, |system| {
                                    system.child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(8.))
                                            .child(
                                                Checkbox::new("launch-at-login")
                                                    .checked(launch_at_login)
                                                    .label("Launch at login")
                                                    .on_click(move |checked, _, cx| {
                                                        let enabled = *checked;
                                                        entity_for_startup.update(
                                                            cx,
                                                            |settings, cx| {
                                                                settings.set_launch_at_login(
                                                                    enabled, cx,
                                                                );
                                                            },
                                                        );
                                                    }),
                                            )
                                            .child(
                                                div().text_color(muted).child(
                                                    "Start Altumflow automatically when you sign in.",
                                                ),
                                            )
                                            .when_some(autostart_error, |group, message| {
                                                group.child(Alert::warning(
                                                    "launch-at-login-error",
                                                    message,
                                                ))
                                            }),
                                    )
                                })
                                .when(show_tray, |system| {
                                    system.child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(8.))
                                            .child(
                                                Checkbox::new("show-tray-icon")
                                                    .checked(show_tray_icon)
                                                    .label("Show icon in system tray")
                                                    .on_click(move |checked, _, cx| {
                                                        let visible = *checked;
                                                        entity_for_tray.update(
                                                            cx,
                                                            |settings, cx| {
                                                                settings
                                                                    .set_show_tray_icon(visible, cx);
                                                            },
                                                        );
                                                    }),
                                            )
                                            .child(
                                                div().text_color(muted).child(
                                                    "Display the Altumflow icon in the system tray for quick access.",
                                                ),
                                            )
                                            .when(tray_icon_save_failed, |group| {
                                                group.child(Alert::warning(
                                                    "tray-icon-save",
                                                    "The tray icon setting is active for this session. Could not save it for next time.",
                                                ))
                                            }),
                                    )
                                }),
                        ),
                )
            })
    }
}

#[allow(clippy::too_many_arguments)]
fn render_shortcut_row(
    entity: &Entity<GeneralSettings>,
    action: GlobalShortcutAction,
    title: &'static str,
    description: &'static str,
    recorder_id: &'static str,
    clear_id: &'static str,
    accessibility_label: &'static str,
    shortcut: Option<GlobalShortcut>,
    is_recording: bool,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let entity_for_record = entity.clone();
    let entity_for_clear = entity.clone();
    let modifiers = shortcut.map(|s| s.modifiers).unwrap_or_default();
    let key_label = shortcut.map(GlobalShortcut::key_label);
    let border_color = if is_recording {
        theme.ring
    } else {
        theme.border
    };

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
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(div().text_color(muted).child(description)),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    Button::new(recorder_id)
                        .outline()
                        .small()
                        .accessibility_label(accessibility_label)
                        .border_color(border_color)
                        .on_click(move |_, window, cx| {
                            entity_for_record.update(cx, |settings, cx| {
                                settings.start_recording_shortcut(action, window, cx);
                            });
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
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.primary)
                                            .child(label),
                                    )
                                }),
                        ),
                )
                .when(shortcut.is_some(), |row| {
                    row.child(
                        Button::new(clear_id)
                            .icon(IconName::Close)
                            .ghost()
                            .xsmall()
                            .accessibility_label("Clear shortcut")
                            .tooltip("Clear shortcut")
                            .on_click(move |_, _, cx| {
                                entity_for_clear.update(cx, |settings, cx| {
                                    settings.clear_shortcut(action, cx);
                                });
                            }),
                    )
                }),
        )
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

fn load_shortcut(
    saved: &serde_json::Value,
    action: GlobalShortcutAction,
    default: Option<GlobalShortcut>,
) -> Option<GlobalShortcut> {
    let shortcuts = saved.get("macos").and_then(|macos| macos.get("shortcuts"));
    match shortcuts.and_then(|map| map.get(action.config_key())) {
        None => default,
        Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(text)) if text.trim().is_empty() => None,
        Some(serde_json::Value::String(text)) => GlobalShortcut::parse(text).or(default),
        Some(_) => default,
    }
}
