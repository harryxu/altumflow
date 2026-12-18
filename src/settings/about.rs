use std::sync::{Arc, LazyLock};

use gpui::{
    App, Entity, FontWeight, Image, ImageFormat,
    component::{
        ActiveTheme, IconName, Sizable,
        button::{Button, ButtonVariants},
        clipboard::Clipboard,
        label::Label,
        progress::Progress,
        switch::Switch,
    },
    div, img,
    prelude::*,
    px,
};

use crate::update::{State, Updates};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const LICENSE: &str = env!("CARGO_PKG_LICENSE");
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

pub(super) fn has_match(query: &str) -> bool {
    super::matches_query(
        query,
        &[
            "About Altumflow",
            "Version",
            "Automatically check for updates",
            "Download update",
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

pub(super) fn render(updates: Entity<Updates>, cx: &App) -> impl IntoElement + use<> {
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
        .child(update_controls(updates, cx))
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

fn update_controls(updates: Entity<Updates>, cx: &App) -> impl IntoElement + use<> {
    let model = updates.read(cx);
    let check = {
        let updates = updates.clone();
        Button::new("check-updates")
            .small()
            .outline()
            .label("Check for Updates")
            .on_click(move |_, _, cx| updates.update(cx, |model, cx| model.check(true, cx)))
    };
    let mut controls = div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.))
        .text_sm();
    controls = match &model.state {
        State::Idle | State::Current => controls
            .when(
                matches!(model.state, State::Current) && model.error.is_none(),
                |view| view.child("You're up to date."),
            )
            .child(check),
        State::Checking => controls.child("Checking for updates…"),
        State::Available(release) => {
            let url = release.notes_url();
            let download = updates.clone();
            let skip = updates.clone();
            controls
                .child(format!("Version {} is available", release.version))
                .when_some(release.package.as_ref(), |view, package| {
                    view.child(
                        Button::new("download-update")
                            .small()
                            .primary()
                            .label(format!(
                                "Download Update · {:.1} MB",
                                package.size as f64 / 1_000_000.
                            ))
                            .on_click(move |_, _, cx| {
                                download.update(cx, |model, cx| model.download(cx))
                            }),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_center()
                        .gap(px(8.))
                        .child(
                            Button::new("release-notes")
                                .small()
                                .link()
                                .label("Release Notes")
                                .on_click(move |_, _, cx| cx.open_url(&url)),
                        )
                        .child(
                            Button::new("skip-update")
                                .small()
                                .ghost()
                                .label("Skip This Version")
                                .on_click(move |_, _, cx| {
                                    skip.update(cx, |model, cx| model.skip(cx))
                                }),
                        )
                        .child(check),
                )
        }
        State::Downloading {
            bytes,
            total,
            cancel,
        } => {
            let fraction = *bytes as f32 / *total as f32;
            let cancel = cancel.clone();
            controls
                .child(format!(
                    "Downloading… {:.1} / {:.1} MB",
                    *bytes as f64 / 1_000_000.,
                    *total as f64 / 1_000_000.
                ))
                .child(
                    Progress::new("update-progress")
                        .small()
                        .w(px(180.))
                        .value(100. * fraction)
                        .accessibility_label("Downloading update"),
                )
                .child(
                    Button::new("cancel-update")
                        .small()
                        .outline()
                        .label("Cancel")
                        .on_click(move |_, _, _| {
                            cancel.store(true, std::sync::atomic::Ordering::Relaxed)
                        }),
                )
        }
        State::Ready(release, path) => {
            #[cfg(target_os = "macos")]
            let (can_install, label) = (true, "Open Disk Image");
            #[cfg(target_os = "linux")]
            let (can_install, label) = (crate::update::appimage().is_some(), "Restart and Update");
            let install = updates.clone();
            let path = path.clone();
            let controls = controls.child(format!("Version {} is in Downloads.", release.version));
            #[cfg(target_os = "macos")]
            let controls = controls
                .child("Open the disk image, quit Altumflow, then drag the app to Applications.");
            controls.child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(px(8.))
                    .when(can_install, |row| {
                        row.child(
                            Button::new("install-update")
                                .small()
                                .primary()
                                .label(label)
                                .on_click(move |_, _, cx| {
                                    install.update(cx, |model, cx| model.install(cx))
                                }),
                        )
                    })
                    .child(
                        Button::new("show-update")
                            .small()
                            .outline()
                            .label("Show in Folder")
                            .on_click(move |_, _, cx| cx.reveal_path(&path)),
                    )
                    .child(check),
            )
        }
        State::Installing => controls.child("Verifying update…"),
    };
    let toggle = updates.clone();
    controls
        .when_some(model.error.clone(), |view, error| {
            view.child(div().text_color(cx.theme().danger).child(error))
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    Switch::new("auto-update-check")
                        .small()
                        .checked(model.automatic)
                        .accessibility_label("Automatically check for updates")
                        .on_change(move |value, _, cx| {
                            toggle.update(cx, |model, cx| model.set_automatic(*value, cx))
                        }),
                )
                .child("Automatically check for updates"),
        )
}
