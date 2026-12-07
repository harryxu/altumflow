use gpui::{
    Context, FontWeight, Pixels, Window,
    base::Selectable,
    component::{
        ActiveTheme, Sizable,
        alert::Alert,
        button::{Button, ButtonGroup},
    },
    div,
    prelude::*,
    px,
};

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
        let muted = cx.theme().muted_foreground;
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
                    .child(div().text_color(muted).child("Applies to source and translated text."))
                    .child(
                        ButtonGroup::new("font-sizes")
                            .small()
                            .children(FONT_SIZES.map(|(option, label)| {
                                Button::new(("font-size", usize::from(option)))
                                    .label(label)
                                    .accessibility_label(format!("Font size {label}"))
                                    .selected(size == option)
                            }))
                            .on_click(cx.listener(|settings, indices: &Vec<usize>, _, cx| {
                                if let Some(&index) = indices.first() {
                                    settings.select_font_size(FONT_SIZES[index].0, cx);
                                }
                            })),
                    )
                    .when(self.save_failed, |panel| {
                        panel.child(Alert::warning(
                            "font-size-save",
                            "The font size is active for this session. Could not save it for next time.",
                        ))
                    }),
            )
    }
}
