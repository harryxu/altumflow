use gpui::{Context, FontWeight, Pixels, Window, div, prelude::*, px};

use crate::popup::{Colors, activate, control};

use super::preferences::PreferenceFile;

const DEFAULT_FONT_SIZE: u16 = 20;
const FONT_SIZES: [(u16, &str); 4] = [(16, "16 px"), (20, "20 px"), (24, "24 px"), (28, "28 px")];

pub(super) struct GeneralSettings {
    font_size: u16,
    file: PreferenceFile,
    save_failed: bool,
}

impl GeneralSettings {
    pub(super) fn load(_: &mut Context<Self>) -> Self {
        let file = PreferenceFile::new("appearance.json");
        let font_size = file
            .load()
            .and_then(|value| value["font_size"].as_u64())
            .and_then(|size| u16::try_from(size).ok())
            .filter(|size| FONT_SIZES.iter().any(|(option, _)| option == size))
            .unwrap_or(DEFAULT_FONT_SIZE);
        Self {
            font_size,
            file,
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
        self.save_failed = self
            .file
            .save(&serde_json::json!({"font_size": self.font_size}))
            .is_err();
        cx.notify();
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
