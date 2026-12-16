use std::{
    borrow::Cow,
    collections::HashMap,
    rc::Rc,
    sync::{Arc, LazyLock, Mutex},
};

use gpui::{
    App, AssetSource, Context, FontWeight, Image, ImageFormat, MouseButton, Pixels, Result,
    SharedString, Window,
    assets::{Assets, IconName as AssetIconName, icon_assets},
    component::{
        ActiveTheme, Icon, Theme, ThemeConfig, ThemeMode, searchable_list::SearchableListItem,
    },
    div, img,
    prelude::*,
    px,
};

use crate::{
    settings::AppSettings,
    translation::{ProviderId, TranslationProvider},
};

icon_assets!(
    ExtraIcons,
    [
        AppWindow,
        ArrowLeftRight,
        Earth,
        GripVertical,
        Pin,
        Square,
        Volume2
    ]
);

/// Application asset source bundling component defaults and the extra
/// Lucide icons instead of embedding the entire Lucide catalog (`AllAssets`).
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(data) = ExtraIcons.load(path)? {
            return Ok(Some(data));
        }
        Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = ExtraIcons.list(path)?;
        paths.extend(Assets.list(path)?);
        Ok(paths)
    }
}

/// Renders the provider's icon in full color, or the default Lucide earth icon
/// in the muted foreground color when the provider has no custom icon.
pub fn provider_icon(
    provider: &dyn TranslationProvider,
    size: Pixels,
    cx: &App,
) -> impl IntoElement {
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
        .clone();

    match image {
        Some(image) => img(image).size(size).flex_shrink_0().into_any_element(),
        None => Icon::new(AssetIconName::Earth)
            .size(size)
            .text_color(cx.theme().muted_foreground)
            .flex_shrink_0()
            .into_any_element(),
    }
}

/// The provider's name, preceded by its icon.
pub fn provider_title(
    provider: &dyn TranslationProvider,
    icon_size: Pixels,
    name: impl IntoElement,
    cx: &App,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(provider_icon(provider, icon_size, cx))
        .child(name)
}

pub fn init(cx: &mut App) {
    gpui::init(cx);
    let light: ThemeConfig =
        serde_json::from_str(include_str!("../assets/themes/macos-classic-light.json"))
            .expect("Invalid macOS Classic Light theme");
    Theme::update(cx, |theme| {
        // GPUI retains the previous shadow setting when a theme omits it.
        Rc::make_mut(&mut theme.dark_theme)
            .shadow
            .get_or_insert(theme.shadow);
        theme.apply_config(&Rc::new(light));
    });
}

pub fn apply_theme_mode(mode: ThemeMode, window: Option<&mut Window>, cx: &mut App) {
    if cx.theme().mode != mode {
        Theme::change(mode, window, cx);
    }
}

pub fn sync_window_theme<V: 'static>(
    settings: gpui::Entity<AppSettings>,
    window: &mut Window,
    cx: &mut Context<V>,
) {
    fn sync(settings: &gpui::Entity<AppSettings>, window: &mut Window, cx: &mut App) {
        let mode = settings
            .read(cx)
            .theme(cx)
            .resolve_mode(window.appearance());
        apply_theme_mode(mode, Some(window), cx);
    }

    sync(&settings, window, cx);
    cx.observe_window_appearance(window, move |_, window, cx| sync(&settings, window, cx))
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

#[cfg(test)]
mod tests {
    use gpui::{
        AssetSource as _,
        assets::IconName as AssetIconName,
        component::{IconName, IconNamed as _},
    };

    use super::AppAssets;

    #[test]
    fn loads_all_used_popup_and_settings_icons() {
        let paths = [
            AssetIconName::AppWindow.path(),
            AssetIconName::ArrowLeftRight.path(),
            AssetIconName::Earth.path(),
            AssetIconName::GripVertical.path(),
            AssetIconName::Pin.path(),
            AssetIconName::Square.path(),
            AssetIconName::Volume2.path(),
            IconName::Search.path(),
            IconName::Settings.path(),
            IconName::Globe.path(),
            IconName::Info.path(),
            IconName::Github.path(),
            IconName::ExternalLink.path(),
            IconName::Close.path(),
            IconName::Copy.path(),
        ];

        for path in paths {
            let bytes = AppAssets
                .load(path.as_ref())
                .unwrap_or_else(|error| panic!("failed to load {path}: {error}"))
                .unwrap_or_else(|| panic!("missing icon asset for {path}"));
            assert!(!bytes.is_empty(), "empty icon asset for {path}");
        }
    }
}
