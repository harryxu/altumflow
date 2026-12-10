use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
};

use gpui::{
    Context, FontWeight, Image, ImageFormat, MouseButton, Pixels, SharedString, Window,
    component::{ActiveTheme, Theme, ThemeMode, searchable_list::SearchableListItem},
    div, img,
    prelude::*,
    px,
};

use crate::translation::{ProviderId, TranslationProvider};

/// Renders the provider's icon in full color, or `None` when the provider has no icon.
pub fn provider_icon(provider: &dyn TranslationProvider, size: Pixels) -> Option<impl IntoElement> {
    // Built once per provider id so image caching sees a stable source across renders.
    static ICONS: LazyLock<Mutex<HashMap<ProviderId, Option<Arc<Image>>>>> =
        LazyLock::new(Mutex::default);

    let image = ICONS
        .lock()
        .unwrap()
        .entry(provider.id())
        .or_insert_with(|| {
            provider
                .icon()
                .map(|svg| Arc::new(Image::from_bytes(ImageFormat::Svg, svg.to_vec())))
        })
        .clone()?;
    Some(img(image).size(size).flex_shrink_0())
}

/// The provider's name, preceded by its icon when it has one.
pub fn provider_title(
    provider: &dyn TranslationProvider,
    icon_size: Pixels,
    name: impl IntoElement,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .children(provider_icon(provider, icon_size))
        .child(name)
}

pub fn follow_system_appearance<V: 'static>(window: &mut Window, cx: &mut Context<V>) {
    fn sync(window: &mut Window, cx: &mut gpui::App) {
        if cx.theme().mode != ThemeMode::from(window.appearance()) {
            Theme::sync_system_appearance(Some(window), cx);
        }
    }

    sync(window, cx);
    cx.observe_window_appearance(window, |_, window, cx| sync(window, cx))
        .detach();
}

#[derive(Clone)]
pub struct SelectOption<T> {
    pub label: &'static str,
    pub value: T,
}

impl<T: Clone + PartialEq + 'static> SearchableListItem for SelectOption<T> {
    type Value = T;

    fn title(&self) -> SharedString {
        self.label.into()
    }

    fn value(&self) -> &T {
        &self.value
    }
}

pub fn window_title(title: &'static str) -> impl IntoElement {
    div()
        .h_full()
        .flex_1()
        .flex()
        .items_center()
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            // Use the press serial for a Wayland compositor move grab.
            cx.stop_propagation();
            window.start_window_move();
        })
        .child(title)
}
