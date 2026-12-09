use std::{fs, path::Path, process::Command};

use gpui::{
    App, Context, Entity, FontWeight, Pixels,
    base::Selectable,
    component::{
        ActiveTheme, Sizable,
        alert::Alert,
        button::{Button, ButtonGroup},
        group_box::{GroupBox, GroupBoxVariants},
    },
    div,
    prelude::*,
    px,
};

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
    save_failed: bool,
    open_directory_failed: bool,
}

impl GeneralSettings {
    pub(super) fn load(file: ConfigFile) -> Self {
        let font_size = file.load()["appearance"]["font_size"]
            .as_u64()
            .and_then(|size| u16::try_from(size).ok())
            .filter(|size| FONT_SIZES.iter().any(|(option, _)| option == size))
            .unwrap_or(DEFAULT_FONT_SIZE);
        Self {
            font_size,
            file,
            save_failed: false,
            open_directory_failed: false,
        }
    }

    pub(super) fn font_size(&self) -> Pixels {
        px(f32::from(self.font_size))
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
                fs::create_dir_all(&directory)
                    .and_then(|()| Command::new("xdg-open").arg(directory).status())
                    .is_ok_and(|status| status.success())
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
        Self::matches_font_size(query) || Self::matches_config_folder(query)
    }

    fn matches_font_size(query: &str) -> bool {
        matches_query(query, FONT_SIZE_KEYWORDS)
    }

    fn matches_config_folder(query: &str) -> bool {
        matches_query(query, CONFIG_FOLDER_KEYWORDS)
    }

    pub(super) fn render_panel(
        entity: &Entity<Self>,
        query: &str,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let state = entity.read(cx);
        let size = state.font_size;
        let save_failed = state.save_failed;
        let open_directory_failed = state.open_directory_failed;
        let show_font_size = Self::matches_font_size(query);
        let show_config_folder = Self::matches_config_folder(query);

        div()
            .id("general-settings")
            .flex()
            .flex_col()
            .gap(px(20.))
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
            .when(show_config_folder, |panel| {
                let entity = entity.clone();
                panel.child(
                    GroupBox::new()
                        .id("general-configuration")
                        .outline()
                        .title("Configuration")
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .items_start()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child("Configuration folder"),
                                )
                                .child(div().text_color(muted).child(
                                    "Open the directory where Altumflow stores its configuration files.",
                                ))
                                .child(
                                    Button::new("open-config-directory")
                                        .outline()
                                        .small()
                                        .label("Open configuration folder")
                                        .on_click(move |_, _, cx| {
                                            entity.update(cx, |settings, cx| {
                                                settings.open_config_directory(cx);
                                            });
                                        }),
                                )
                                .when(open_directory_failed, |group| {
                                    group.child(Alert::warning(
                                        "config-directory-open",
                                        "Could not open the configuration folder.",
                                    ))
                                }),
                        ),
                )
            })
    }
}
