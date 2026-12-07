use std::{env, fs, io, path::PathBuf};

use gpui::{Context, FontWeight, Pixels, Window, div, prelude::*, px};

use crate::popup::{Colors, activate, control};

const DEFAULT_FONT_SIZE: u16 = 20;
const FONT_SIZES: [(u16, &str); 4] = [(16, "16 px"), (20, "20 px"), (24, "24 px"), (28, "28 px")];

pub(super) struct GeneralSettings {
    font_size: u16,
    path: Option<PathBuf>,
    save_failed: bool,
}

impl GeneralSettings {
    pub(super) fn load(_: &mut Context<Self>) -> Self {
        let path = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
            .map(|path| path.join("altumflow/appearance.json"));
        let font_size = path
            .as_ref()
            .and_then(|path| fs::read(path).ok())
            .and_then(|contents| serde_json::from_slice::<serde_json::Value>(&contents).ok())
            .and_then(|value| value["font_size"].as_u64())
            .and_then(|size| u16::try_from(size).ok())
            .filter(|size| FONT_SIZES.iter().any(|(option, _)| option == size))
            .unwrap_or(DEFAULT_FONT_SIZE);
        Self {
            font_size,
            path,
            save_failed: false,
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
        self.save_failed = self.save().is_err();
        cx.notify();
    }

    fn save(&self) -> io::Result<()> {
        let path = self.path.as_ref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "Could not find the configuration directory",
            )
        })?;
        let directory = path
            .parent()
            .expect("appearance settings have a config directory");
        fs::create_dir_all(directory)?;
        let pending = directory.join(format!(".appearance-{}.tmp", std::process::id()));
        let contents = serde_json::json!({"font_size": self.font_size}).to_string();
        let result = fs::write(&pending, contents).and_then(|()| fs::rename(&pending, path));
        if result.is_err() {
            let _ = fs::remove_file(pending);
        }
        result
    }
}

impl Render for GeneralSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let color = Colors::for_appearance(cx.window_appearance());
        let size = self.font_size;
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(super::heading("General"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Font size"))
                    .child(div().text_color(color.muted).child("Applies to source and translated text."))
                    .child(
                        div().flex().gap(px(4.)).flex_wrap().children(FONT_SIZES.map(|(option, label)| {
                            activate(
                                control(("font-size", usize::from(option)), label, color)
                                    .min_w(px(52.))
                                    .h(px(32.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .tab_index(0)
                                    .aria_label(format!("Font size {label}"))
                                    .aria_toggled(if size == option {
                                            gpui::accesskit::Toggled::True
                                        } else {
                                            gpui::accesskit::Toggled::False
                                        })
                                    .bg(color.panel)
                                    .when(size == option, |style| {
                                        style.bg(color.selection).text_color(color.text).font_weight(FontWeight::SEMIBOLD)
                                    }),
                                cx.listener(move |settings, _: &(), _, cx| settings.select_font_size(option, cx)),
                            )
                        })),
                    )
                    .when(self.save_failed, |panel| {
                        panel.child(div().text_color(color.muted).child(
                            "The font size is active for this session. Could not save it for next time.",
                        ))
                    }),
            )
    }
}
