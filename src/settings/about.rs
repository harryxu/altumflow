use std::sync::{Arc, LazyLock};

use gpui::{
    App, FontWeight, Image, ImageFormat,
    component::{
        ActiveTheme, IconName, Sizable,
        button::{Button, ButtonVariants},
        clipboard::Clipboard,
        label::Label,
    },
    div, img,
    prelude::*,
    px,
};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const LICENSE: &str = env!("CARGO_PKG_LICENSE");
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

pub(super) fn has_match(query: &str) -> bool {
    super::matches_query(
        query,
        &[
            "About Altumflow",
            "Version",
            VERSION,
            "GitHub",
            "Report an issue",
            "License",
            LICENSE,
            "Copyright",
            "harryxu",
        ],
    )
}

fn link(id: &'static str, label: &'static str, url: &'static str) -> Button {
    Button::new(id)
        .role(gpui::accesskit::Role::Link)
        .small()
        .label(label)
        .on_click(move |_, _, cx| cx.open_url(url))
}

pub(super) fn render(cx: &App) -> impl IntoElement + use<> {
    static ICON: LazyLock<Arc<Image>> = LazyLock::new(|| {
        Arc::new(Image::from_bytes(
            ImageFormat::Svg,
            include_bytes!("../../assets/Icon.svg").to_vec(),
        ))
    });
    let muted = cx.theme().muted_foreground;

    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .text_center()
        .py(px(12.))
        .gap(px(16.))
        .child(img(ICON.clone()).size(px(76.)).flex_shrink_0())
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.))
                .child(
                    Label::new("Altumflow")
                        .text_size(px(24.))
                        .line_height(px(30.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .text_color(muted)
                        .child(format!("Version {VERSION}"))
                        .child(
                            Clipboard::new("about-copy-version")
                                .value(VERSION)
                                .accessibility_label("Copy version")
                                .tooltip("Copy version"),
                        ),
                ),
        )
        .child("Translate selected text and hear it read aloud.")
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .justify_center()
                .gap(px(8.))
                .child(
                    link("about-github", "GitHub", REPOSITORY)
                        .icon(IconName::Github)
                        .outline(),
                )
                .child(
                    link(
                        "about-issues",
                        "Report an issue",
                        concat!(env!("CARGO_PKG_REPOSITORY"), "/issues/new"),
                    )
                    .icon(IconName::ExternalLink)
                    .outline(),
                ),
        )
        .child(
            div()
                .w_full()
                .border_t_1()
                .border_color(cx.theme().border)
                .pt(px(12.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.))
                .text_color(muted)
                .text_size(px(12.))
                .child(
                    link(
                        "about-license",
                        LICENSE,
                        "https://www.gnu.org/licenses/gpl-3.0.html",
                    )
                    .link(),
                )
                .child("© 2026 harryxu and Altumflow contributors"),
        )
}
