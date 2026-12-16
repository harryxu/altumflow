use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, Mutex},
};

use gpui::{
    AnyElement, App, Context, ScrollDelta, TestAppContext, Window, div, point, px,
    test::{TestEventExt, TestWindowExt},
};

use super::*;
use crate::{
    settings::{
        ProviderPanel, ProviderSettings, SettingsWindow, preferences::ConfigFile,
    },
    translation::{
        ProviderId, Translation, TranslationBackend, TranslationError, TranslationProvider,
        UnconfiguredBackend,
    },
};

type Request = (String, Option<Language>, Language);

mod speech_session;

const STUB_UNCONFIGURED: ProviderId = ProviderId("stub-unconfigured");
const STUB_READY: ProviderId = ProviderId("stub-ready");

#[derive(Default)]
struct RecordingBackend(Mutex<Vec<Request>>);

impl TranslationBackend for RecordingBackend {
    fn translate(
        &self,
        source: &str,
        source_language: Option<Language>,
        target: Language,
    ) -> Result<Translation, TranslationError> {
        self.0
            .lock()
            .unwrap()
            .push((source.to_owned(), source_language, target));
        Ok(Translation {
            text: "Fixture translation".to_owned(),
        })
    }
}

struct StubProvider {
    id: ProviderId,
    name: &'static str,
}

impl TranslationProvider for StubProvider {
    fn id(&self) -> ProviderId {
        self.id
    }

    fn name(&self) -> &'static str {
        self.name
    }
}

struct StubProviderSettings {
    provider: StubProvider,
    enabled: Cell<bool>,
    backend: Arc<dyn TranslationBackend>,
}

impl StubProviderSettings {
    fn new(
        id: ProviderId,
        name: &'static str,
        backend: Arc<dyn TranslationBackend>,
    ) -> Rc<dyn ProviderSettings> {
        Rc::new(Self {
            provider: StubProvider { id, name },
            enabled: Cell::new(true),
            backend,
        })
    }
}

impl ProviderSettings for StubProviderSettings {
    fn provider(&self) -> &dyn TranslationProvider {
        &self.provider
    }

    fn is_enabled(&self, _: &App) -> bool {
        self.enabled.get()
    }

    fn set_enabled(&self, enabled: bool, _: &mut App) {
        self.enabled.set(enabled);
    }

    fn backend(&self, _: &App) -> Option<Arc<dyn TranslationBackend>> {
        self.enabled.get().then(|| self.backend.clone())
    }

    fn subscribe_changes(&self, _: &mut Context<AppSettings>) {}

    fn open_panel(
        &self,
        _: &mut Window,
        _: &mut Context<SettingsWindow>,
    ) -> Box<dyn ProviderPanel> {
        Box::new(StubPanel(self.provider.name))
    }
}

struct StubPanel(&'static str);

impl ProviderPanel for StubPanel {
    fn has_match(&self, query: &str, _: &App) -> bool {
        query.trim().is_empty() || self.0.to_lowercase().contains(&query.trim().to_lowercase())
    }

    fn render(&self, _: &str, _: &App) -> AnyElement {
        div().into_any_element()
    }
}

#[derive(Default)]
struct FakePopupHost {
    still_focused: Mutex<bool>,
    manages_dismiss_and_pin: bool,
    fail_pin: bool,
    mode_calls: Mutex<Vec<(PopupMode, bool)>>,
}

impl PopupHost for FakePopupHost {
    fn popup_still_focused(&self) -> bool {
        *self.still_focused.lock().unwrap()
    }

    fn manages_dismiss_and_pin_on_open(&self) -> bool {
        self.manages_dismiss_and_pin
    }

    fn set_mode(&self, mode: PopupMode, auto_dismiss: bool) -> anyhow::Result<()> {
        self.mode_calls.lock().unwrap().push((mode, auto_dismiss));
        if self.fail_pin {
            anyhow::bail!("fake compositor pin error");
        }
        Ok(())
    }
}

async fn open_popup_with(
    source_language: Option<Language>,
    config: ConfigFile,
    providers: Vec<Rc<dyn ProviderSettings>>,
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<Popup>, Entity<AppSettings>) {
    open_popup_with_host(
        source_language,
        config,
        providers,
        Arc::new(FakePopupHost::default()),
        false,
        cx,
    )
    .await
}

async fn open_popup_with_host(
    source_language: Option<Language>,
    config: ConfigFile,
    providers: Vec<Rc<dyn ProviderSettings>>,
    host: Arc<dyn PopupHost>,
    auto_dismiss: bool,
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<Popup>, Entity<AppSettings>) {
    let (settings, open) = cx.update(|cx| {
        crate::ui::init(cx);
        Popup::bind_keys(cx);
        let settings = cx.new(|cx| AppSettings::with_providers(config, providers, cx));
        let open = Popup::open(
            Ok(None),
            Rc::new(RefCell::new(PopupSession {
                source: source_language,
                ..PopupSession::default()
            })),
            settings.clone(),
            host,
            Instant::now(),
            auto_dismiss,
            cx,
        );
        (settings, open)
    });
    let (handle, view) = open.await.unwrap();
    (handle, view, settings)
}

async fn open_popup(
    source_language: Option<Language>,
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Arc<RecordingBackend>) {
    let backend = Arc::new(RecordingBackend::default());
    let providers = vec![
        StubProviderSettings::new(
            STUB_UNCONFIGURED,
            "Unconfigured Stub",
            Arc::new(UnconfiguredBackend("Configure stub in Settings.")),
        ),
        StubProviderSettings::new(STUB_READY, "Ready Stub", backend.clone()),
    ];
    let (handle, _, _) =
        open_popup_with(source_language, ConfigFile::default(), providers, cx).await;
    (handle, backend)
}

fn assert_languages(window: &Window, source: &str, target: &str) {
    assert_eq!(window.find("source-language").value(), Some(source));
    assert_eq!(window.find("target-language").value(), Some(target));
}

#[gpui::test]
async fn source_text_grows_to_three_rows_and_scrolls_on_overflow(cx: &mut TestAppContext) {
    let (handle, popup, _) = open_popup_with(None, ConfigFile::default(), vec![], cx).await;
    cx.update_window(handle, |_, window, cx| {
        let source = popup.read(cx).source.clone();
        let assert_rows = |rows: f32, window: &mut Window, cx: &mut App| {
            window.render_frame(cx);
            window.render_frame(cx);
            let input = source.read(cx);
            let height = input.text_bounds().unwrap().size.height;
            let expected = input.line_height().unwrap() * rows;
            assert!(
                f32::from(height - expected).abs() <= 1.,
                "expected {rows} rows ({expected:?}), got {height:?}"
            );
        };

        assert_rows(1., window, cx);
        window.input("First line", cx);
        assert_rows(1., window, cx);
        window.press("shift-enter", cx);
        window.input("Second line", cx);
        assert_rows(2., window, cx);
        window.press("shift-enter", cx);
        window.input("Third line", cx);
        assert_rows(3., window, cx);
        window.scroll("source-text", ScrollDelta::Lines(point(0., -3.)), cx);
        assert_eq!(source.read(cx).scroll_offset().y, px(0.));

        source.update(cx, |input, cx| {
            input.set_value("Wrapped text ".repeat(100), window, cx);
        });
        assert_rows(3., window, cx);
        assert!(source.read(cx).display_map().wrap_row_count() > 3);
        assert_eq!(source.read(cx).scroll_offset().y, px(0.));

        let bounds = window.find("source-text").bounds();
        let thumb = point(bounds.right() - px(5.), bounds.top() + px(8.));
        window.drag(thumb, point(thumb.x, bounds.bottom() - px(1.)), cx);
        let dragged_offset = source.read(cx).scroll_offset().y;
        assert!(dragged_offset < px(0.));
        window.scroll("source-text", ScrollDelta::Lines(point(0., 3.)), cx);
        assert!(source.read(cx).scroll_offset().y > dragged_offset);

        source.update(cx, |input, cx| input.set_value("Short", window, cx));
        assert_rows(1., window, cx);
        assert_eq!(source.read(cx).scroll_offset().y, px(0.));
    })
    .unwrap();
}

#[gpui::test]
async fn auto_detect_disables_language_swap(cx: &mut TestAppContext) {
    let (handle, backend) = open_popup(None, cx).await;
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("swap-languages").disabled(), Some(true));
        window.click("swap-languages", cx);
        assert_languages(window, "Auto detect", "Chinese");
    })
    .unwrap();
    cx.run_until_parked();
    assert!(backend.0.lock().unwrap().is_empty());
}

#[gpui::test]
async fn swaps_languages_without_translating_empty_source(cx: &mut TestAppContext) {
    let (handle, backend) = open_popup(Some(Language::English), cx).await;
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_languages(window, "English", "Chinese");
        window.click("swap-languages", cx);
        assert_languages(window, "Chinese", "English");
    })
    .unwrap();
    cx.run_until_parked();
    assert!(backend.0.lock().unwrap().is_empty());
}

#[gpui::test]
async fn swapping_languages_translates_unsubmitted_source(cx: &mut TestAppContext) {
    let (handle, backend) = open_popup(Some(Language::English), cx).await;
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("swap fixture", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(backend.0.lock().unwrap().is_empty());

    cx.update_window(handle, |_, window, cx| {
        window.click("swap-languages", cx);
        assert_languages(window, "Chinese", "English");
    })
    .unwrap();
    cx.run_until_parked();
    let requests = backend.0.lock().unwrap();
    assert_eq!(requests.len(), 1);
    let (text, source, target) = &requests[0];
    assert_eq!(text, "swap fixture");
    assert_eq!(source.map(Language::name), Some("Chinese"));
    assert_eq!(target.name(), "English");
}

#[gpui::test]
async fn escape_closes_the_language_menu_before_the_popup(cx: &mut TestAppContext) {
    let (handle, _) = open_popup(None, cx).await;
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("target-language", cx);
        assert_eq!(window.find("target-language").expanded(), Some(true));
        window.press("escape", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, _| {
        assert_eq!(window.find("target-language").expanded(), Some(false));
    })
    .expect("the translation popup should still be open");
}

#[gpui::test]
async fn configuration_error_shows_settings_button_and_opens_provider_panel(
    cx: &mut TestAppContext,
) {
    let (handle, _) = open_popup(Some(Language::English), cx).await;
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("hello", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .try_find("provider-config-settings-stub-unconfigured")
                .is_some()
        );
        assert!(
            window
                .try_find("provider-config-settings-stub-ready")
                .is_none()
        );
        window.click("provider-config-settings-stub-unconfigured", cx);
    })
    .unwrap();
    cx.run_until_parked();

    let windows = cx.windows();
    let settings_window = windows
        .into_iter()
        .find(|window| *window != handle)
        .expect("clicking Settings should open the settings window");
    cx.update_window(settings_window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .try_find("provider-enabled-stub-unconfigured")
                .is_some()
        );
        assert!(window.try_find("open-config-directory").is_none());
    })
    .unwrap();
}

#[gpui::test]
async fn runtime_error_hides_settings_button(cx: &mut TestAppContext) {
    struct FailingBackend;
    impl TranslationBackend for FailingBackend {
        fn translate(
            &self,
            _: &str,
            _: Option<Language>,
            _: Language,
        ) -> Result<Translation, TranslationError> {
            Err(TranslationError::Runtime("Network error"))
        }
    }

    let providers = vec![StubProviderSettings::new(
        STUB_READY,
        "Failing Stub",
        Arc::new(FailingBackend),
    )];
    let (handle, _, _) = open_popup_with(
        Some(Language::English),
        ConfigFile::default(),
        providers,
        cx,
    )
    .await;
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("hello", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .try_find("provider-config-settings-stub-ready")
                .is_none()
        );
    })
    .unwrap();
}

#[gpui::test]
async fn popup_preferences_persist_to_injected_config_file(cx: &mut TestAppContext) {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("altumflow-popup-prefs-{unique}"));
    let config = ConfigFile::with_directory(dir.clone());
    let providers = vec![StubProviderSettings::new(
        STUB_READY,
        "Ready Stub",
        Arc::new(RecordingBackend::default()),
    )];

    let (handle, _, _) =
        open_popup_with(Some(Language::English), config.clone(), providers, cx).await;
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("pin", cx);
        window.click("provider-stub-ready", cx);
    })
    .unwrap();
    cx.run_until_parked();

    let reloaded = cx.update(|cx| {
        let providers = vec![StubProviderSettings::new(
            STUB_READY,
            "Ready Stub",
            Arc::new(RecordingBackend::default()),
        )];
        cx.new(|cx| AppSettings::with_providers(config, providers, cx))
    });
    cx.update(|cx| {
        let settings = reloaded.read(cx);
        assert!(settings.popup_mode().is_pinned());
        assert!(!settings.provider_expanded(STUB_READY));
    });

    let _ = std::fs::remove_dir_all(dir);
}

#[gpui::test]
async fn drag_reorders_providers_persists_and_preserves_translations(cx: &mut TestAppContext) {
    struct StaticBackend {
        text: &'static str,
        calls: Mutex<usize>,
    }

    impl TranslationBackend for StaticBackend {
        fn translate(
            &self,
            _: &str,
            _: Option<Language>,
            _: Language,
        ) -> Result<Translation, TranslationError> {
            *self.calls.lock().unwrap() += 1;
            Ok(Translation {
                text: self.text.to_owned(),
            })
        }
    }

    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("altumflow-popup-order-{unique}"));
    let config = ConfigFile::with_directory(dir.clone());

    let stub_a = ProviderId("stub-a");
    let stub_b = ProviderId("stub-b");
    let stub_c = ProviderId("stub-c");
    let backend_a = Arc::new(StaticBackend {
        text: "Alpha",
        calls: Mutex::new(0),
    });
    let backend_b = Arc::new(StaticBackend {
        text: "Beta",
        calls: Mutex::new(0),
    });
    let backend_c = Arc::new(StaticBackend {
        text: "Gamma",
        calls: Mutex::new(0),
    });
    let disabled_b = Rc::new(StubProviderSettings {
        provider: StubProvider {
            id: stub_b,
            name: "Stub B",
        },
        enabled: Cell::new(false),
        backend: backend_b.clone(),
    });
    let providers: Vec<Rc<dyn ProviderSettings>> = vec![
        StubProviderSettings::new(stub_a, "Stub A", backend_a.clone()),
        disabled_b,
        StubProviderSettings::new(stub_c, "Stub C", backend_c.clone()),
    ];

    let (handle, _, settings) =
        open_popup_with(Some(Language::English), config.clone(), providers, cx).await;

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("hello", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();

    assert_eq!(*backend_a.calls.lock().unwrap(), 1);
    assert_eq!(*backend_c.calls.lock().unwrap(), 1);

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let a_y = window.find("provider-stub-a").bounds().origin.y;
        let c_y = window.find("provider-stub-c").bounds().origin.y;
        assert!(a_y < c_y);
        assert!(window.try_find("provider-icon-stub-a").is_some());
        assert!(window.try_find("provider-icon-stub-c").is_some());
        assert!(window.try_find("provider-drag-stub-a").is_none());
        assert!(window.try_find("provider-drag-stub-c").is_none());

        // Hovering Stub C's icon reveals its drag handle and hides its provider icon.
        window.hover("provider-icon-stub-c", cx);
        assert!(window.try_find("provider-icon-stub-a").is_some());
        assert!(window.try_find("provider-drag-stub-a").is_none());
        assert!(window.try_find("provider-icon-stub-c").is_none());
        assert!(window.try_find("provider-drag-stub-c").is_some());

        // Clicking the drag handle without dragging must not collapse the card.
        window.click("provider-drag-stub-c", cx);
        window.render_frame(cx);
        assert!(settings.read(cx).provider_expanded(stub_c));

        // Drag Stub C onto Stub A to move Stub C above Stub A.
        window.drag_to("provider-drag-stub-c", "provider-stub-a", cx);
    })
    .unwrap();
    cx.run_until_parked();

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let a_y = window.find("provider-stub-a").bounds().origin.y;
        let c_y = window.find("provider-stub-c").bounds().origin.y;
        assert!(c_y < a_y);
        assert!(settings.read(cx).provider_expanded(stub_a));
        assert!(settings.read(cx).provider_expanded(stub_c));

        // Copy shortcut copies the newly first provider's translation.
        #[cfg(target_os = "macos")]
        window.press("cmd-shift-c", cx);
        #[cfg(not(target_os = "macos"))]
        window.press("ctrl-shift-c", cx);
    })
    .unwrap();
    cx.run_until_parked();

    // Order persisted with disabled `stub-b` preserved after `stub-a`.
    assert_eq!(
        cx.update(|cx| settings.read(cx).provider_ids()),
        vec![stub_c, stub_a, stub_b]
    );
    // Reordering must not re-trigger translations.
    assert_eq!(*backend_a.calls.lock().unwrap(), 1);
    assert_eq!(*backend_c.calls.lock().unwrap(), 1);
    // Clipboard received the new first provider's translation.
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("Gamma"));

    // Reopening a fresh popup with reloaded settings displays the saved order.
    let fresh_providers: Vec<Rc<dyn ProviderSettings>> = vec![
        StubProviderSettings::new(stub_a, "Stub A", backend_a),
        StubProviderSettings::new(stub_b, "Stub B", backend_b),
        StubProviderSettings::new(stub_c, "Stub C", backend_c),
    ];
    let (reopened_handle, _, _) =
        open_popup_with(Some(Language::English), config, fresh_providers, cx).await;
    cx.update_window(reopened_handle, |_, window, cx| {
        window.render_frame(cx);
        let c_y = window.find("provider-stub-c").bounds().origin.y;
        let a_y = window.find("provider-stub-a").bounds().origin.y;
        let b_y = window.find("provider-stub-b").bounds().origin.y;
        assert!(c_y < a_y);
        assert!(a_y < b_y);
    })
    .unwrap();

    let _ = std::fs::remove_dir_all(dir);
}

#[gpui::test]
async fn single_visible_provider_hides_drag_handle(cx: &mut TestAppContext) {
    let providers = vec![StubProviderSettings::new(
        STUB_READY,
        "Ready Stub",
        Arc::new(RecordingBackend::default()),
    )];
    let (handle, _, _) = open_popup_with(
        Some(Language::English),
        ConfigFile::default(),
        providers,
        cx,
    )
    .await;

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("provider-stub-ready").is_some());
        assert!(window.try_find("provider-icon-stub-ready").is_some());
        assert!(window.try_find("provider-drag-stub-ready").is_none());

        window.hover("provider-icon-stub-ready", cx);
        assert!(window.try_find("provider-icon-stub-ready").is_some());
        assert!(window.try_find("provider-drag-stub-ready").is_none());
    })
    .unwrap();
}

#[gpui::test]
async fn only_hovering_provider_name_or_icon_reveals_drag_handle(cx: &mut TestAppContext) {
    let stub_a = ProviderId("stub-a");
    let stub_c = ProviderId("stub-c");
    let providers = vec![
        StubProviderSettings::new(stub_a, "Stub A", Arc::new(RecordingBackend::default())),
        StubProviderSettings::new(stub_c, "Stub C", Arc::new(RecordingBackend::default())),
    ];
    let (handle, _, settings) = open_popup_with(
        Some(Language::English),
        ConfigFile::default(),
        providers,
        cx,
    )
    .await;

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("hello", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("provider-icon-stub-a").is_some());
        assert!(window.try_find("provider-icon-stub-c").is_some());
        assert!(window.try_find("provider-drag-stub-a").is_none());
        assert!(window.try_find("provider-drag-stub-c").is_none());

        let header_bounds = window.find("provider-header-stub-a").bounds();
        let icon_bounds = window.find("provider-icon-stub-a").bounds();

        // Hovering the empty space in the middle leaves the icon in place.
        window.hover("provider-header-stub-a", cx);
        assert!(window.try_find("provider-icon-stub-a").is_some());
        assert!(window.try_find("provider-drag-stub-a").is_none());

        // Move onto the name, past the icon and its 8 px gap.
        window.pointer_move(
            point(icon_bounds.right() + px(12.), icon_bounds.center().y),
            None,
            cx,
        );
        assert!(window.try_find("provider-icon-stub-a").is_none());
        assert!(window.try_find("provider-drag-stub-a").is_some());
        assert_eq!(window.find("provider-drag-stub-a").bounds(), icon_bounds);
        assert_eq!(window.find("provider-header-stub-a").bounds(), header_bounds);
        assert!(window.try_find("provider-icon-stub-c").is_some());
        assert!(window.try_find("provider-drag-stub-c").is_none());

        window.pointer_move(
            point(header_bounds.right() - px(16.), header_bounds.center().y),
            None,
            cx,
        );
        assert!(window.try_find("provider-icon-stub-a").is_some());
        assert!(window.try_find("provider-drag-stub-a").is_none());

        window.hover("provider-icon-stub-a", cx);
        assert!(window.try_find("provider-drag-stub-a").is_some());
        window.hover("provider-header-stub-a", cx);
        assert!(window.try_find("provider-icon-stub-a").is_some());
        assert!(window.try_find("provider-drag-stub-a").is_none());

        // Moving directly between icons transfers the handle to the next provider.
        window.hover("provider-icon-stub-a", cx);
        window.hover("provider-icon-stub-c", cx);
        assert!(window.try_find("provider-icon-stub-a").is_some());
        assert!(window.try_find("provider-drag-stub-a").is_none());
        assert!(window.try_find("provider-icon-stub-c").is_none());
        assert!(window.try_find("provider-drag-stub-c").is_some());

        // Moving into the expanded card body below Stub C's header hides the drag handle again.
        let card_c_bounds = window.find("provider-stub-c").bounds();
        let header_c_bounds = window.find("provider-header-stub-c").bounds();
        assert!(
            card_c_bounds.origin.y + card_c_bounds.size.height
                > header_c_bounds.origin.y + header_c_bounds.size.height + px(12.)
        );
        window.pointer_move(
            point(
                header_c_bounds.center().x,
                card_c_bounds.origin.y + card_c_bounds.size.height - px(8.),
            ),
            None,
            cx,
        );
        assert!(window.try_find("provider-icon-stub-a").is_some());
        assert!(window.try_find("provider-icon-stub-c").is_some());
        assert!(window.try_find("provider-drag-stub-a").is_none());
        assert!(window.try_find("provider-drag-stub-c").is_none());

        window.click("provider-header-stub-a", cx);
        assert!(!settings.read(cx).provider_expanded(stub_a));
    })
    .unwrap();
}

#[gpui::test]
async fn failed_window_mode_change_shows_warning_without_touching_compositor(
    cx: &mut TestAppContext,
) {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("altumflow-popup-pin-{unique}"));
    let config = ConfigFile::with_directory(dir.clone());
    let host = Arc::new(FakePopupHost {
        fail_pin: true,
        ..Default::default()
    });
    let providers = vec![StubProviderSettings::new(
        STUB_READY,
        "Ready Stub",
        Arc::new(RecordingBackend::default()),
    )];
    let (handle, view, settings) = open_popup_with_host(
        Some(Language::English),
        config,
        providers,
        host.clone(),
        true,
        cx,
    )
    .await;

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).mode_warning, None);
        window.click("pin", cx);
    })
    .unwrap();
    cx.run_until_parked();

    assert_eq!(
        *host.mode_calls.lock().unwrap(),
        vec![(PopupMode::AlwaysOnTop, false)]
    );
    cx.update(|cx| {
        assert!(settings.read(cx).popup_mode().is_pinned());
        assert_eq!(
            view.read(cx).mode_warning,
            Some("Could not apply the window mode.")
        );
    });

    let _ = std::fs::remove_dir_all(dir);
}

#[gpui::test]
async fn language_select_filters_options_by_search_query(cx: &mut TestAppContext) {
    let (handle, _) = open_popup(Some(Language::English), cx).await;
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("target-language", cx);
        window.render_frame(cx);
        window.input("jap", cx);
    })
    .unwrap();
    cx.run_until_parked();

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_languages(window, "English", "Japanese");
    })
    .unwrap();
}

#[cfg(target_os = "macos")]
#[gpui::test]
async fn macos_cmd_shortcuts_close_popup_and_open_settings(cx: &mut TestAppContext) {
    let (handle, _, _) =
        open_popup_with(Some(Language::English), ConfigFile::default(), vec![], cx).await;
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("cmd-w", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(cx.update_window(handle, |_, _, _| ()).is_err());

    let (handle, _, settings) =
        open_popup_with(Some(Language::English), ConfigFile::default(), vec![], cx).await;
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("cmd-,", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(cx.update(|cx| settings.read(cx).window_is_open()));
}

#[cfg(target_os = "macos")]
#[gpui::test]
async fn macos_popup_hides_top_right_close_button(cx: &mut TestAppContext) {
    let (handle, _, _) =
        open_popup_with(Some(Language::English), ConfigFile::default(), vec![], cx).await;
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("pin").is_some());
        assert!(window.try_find("settings").is_some());
        assert!(window.try_find("close").is_none());
    })
    .unwrap();
}

#[test]
fn resolves_saved_popup_placement_across_multiple_displays() {
    use gpui::{Bounds, DisplayId, point, px, size};

    let popup_size = size(px(520.), px(508.));
    let external = DisplayId::new(1);
    let builtin = DisplayId::new(2);
    let disconnected = DisplayId::new(3);
    // GPUI reports each macOS display's bounds in display-local coordinates.
    let displays = [
        (external, Bounds::new(point(px(0.), px(0.)), size(px(2560.), px(1440.)))),
        (builtin, Bounds::new(point(px(0.), px(0.)), size(px(1512.), px(982.)))),
    ];
    let fallback_centered = Bounds::new(point(px(496.), px(237.)), popup_size);

    assert_eq!(
        super::resolve_popup_placement(None, popup_size, &displays, Some(builtin), fallback_centered),
        super::PopupPlacement {
            display_id: Some(builtin),
            bounds: fallback_centered,
        }
    );

    let saved_on_builtin = super::SavedPopupPosition {
        display_id: builtin,
        origin: point(px(180.), px(120.)),
    };
    assert_eq!(
        super::resolve_popup_placement(
            Some(saved_on_builtin),
            popup_size,
            &displays,
            Some(external),
            fallback_centered,
        ),
        super::PopupPlacement {
            display_id: Some(builtin),
            bounds: Bounds::new(saved_on_builtin.origin, popup_size),
        }
    );

    let saved_on_disconnected = super::SavedPopupPosition {
        display_id: disconnected,
        origin: point(px(180.), px(120.)),
    };
    assert_eq!(
        super::resolve_popup_placement(
            Some(saved_on_disconnected),
            popup_size,
            &displays,
            Some(builtin),
            fallback_centered,
        ),
        super::PopupPlacement {
            display_id: Some(builtin),
            bounds: fallback_centered,
        }
    );

    let offscreen_on_builtin = super::SavedPopupPosition {
        display_id: builtin,
        origin: point(px(2000.), px(120.)),
    };
    assert_eq!(
        super::resolve_popup_placement(
            Some(offscreen_on_builtin),
            popup_size,
            &displays,
            Some(builtin),
            fallback_centered,
        ),
        super::PopupPlacement {
            display_id: Some(builtin),
            bounds: fallback_centered,
        }
    );
}

#[gpui::test]
async fn speech_checks_configuration_on_click_and_opens_speech_settings(cx: &mut TestAppContext) {
    let backend = Arc::new(RecordingBackend::default());
    let (popup, _, settings) = open_popup_with(
        None,
        ConfigFile::default(),
        vec![StubProviderSettings::new(STUB_READY, "Ready Stub", backend.clone())],
        cx,
    )
    .await;
    if cfg!(target_os = "macos") {
        assert!(cx.update(|cx| AppSettings::open_speech(settings, cx)).await);
        let panel = cx.windows().into_iter().find(|w| *w != popup).unwrap();
        crate::settings::choose_speech_provider(panel, "None", cx);
        cx.update_window(panel, |_, window, cx| {
            window.click("close-settings", cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
    cx.update_window(popup, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("speak-source").disabled(), Some(true));
        window.input("   ", cx);
        assert_eq!(window.find("speak-source").disabled(), Some(true));
        window.input("unsubmitted", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(popup, |_, window, cx| {
        window.render_frame(cx);
        assert_ne!(window.find("speak-source").disabled(), Some(true));
        assert!(window.try_find("open-speech-settings").is_none());
        window.click("speak-source", cx);
        window.click("open-speech-settings", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let settings = cx.windows().into_iter().find(|w| *w != popup).unwrap();
    cx.update_window(settings, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("open-config-directory").is_none());
        #[cfg(any(debug_assertions, target_os = "macos"))]
        assert_eq!(window.find("speech-providers").value(), Some("None"));
        window.click((gpui::ElementId::from("general"), "0"), cx);
        assert!(window.try_find("open-config-directory").is_some());
    })
    .unwrap();
    cx.update_window(popup, |_, window, cx| {
        window.render_frame(cx);
        window.click("speak-source", cx);
        window.click("open-speech-settings", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(settings, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("open-config-directory").is_none());
    })
    .unwrap();
    assert!(backend.0.lock().unwrap().is_empty());
}

#[cfg(debug_assertions)]
#[gpui::test]
async fn speech_plays_unsubmitted_text_and_cancels_on_edits_replay_and_replacement(
    cx: &mut TestAppContext,
) {
    use std::time::Duration;

    let (popup, view, settings) =
        open_popup_with(Some(Language::English), ConfigFile::default(), vec![], cx).await;
    let open = cx.update(|cx| AppSettings::open_speech(settings.clone(), cx));
    assert!(open.await);
    let panel = cx.windows().into_iter().find(|w| *w != popup).unwrap();
    crate::settings::choose_speech_provider(panel, "Mock local model", cx);
    cx.update_window(panel, |_, window, cx| {
        window.click("mock-model-toggle", cx);
        window.click("close-settings", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(popup, |_, window, cx| {
        window.render_frame(cx);
        let source = view.read(cx).source.clone();
        source.update(cx, |input, cx| input.focus(window, cx));
        window.input("hello", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(popup, |_, window, cx| {
        window.click("speak-source", cx);
        assert_eq!(window.find("speak-source").label(), Some("Stop"));
        window.click("speak-source", cx);
        assert_eq!(window.find("speak-source").label(), Some("Read aloud"));
        window.click("speak-source", cx);
        let source = view.read(cx).source.clone();
        source.update(cx, |input, cx| input.focus(window, cx));
        window.input("!", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(popup, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("speak-source").label(), Some("Read aloud"));
        window.click("speak-source", cx);
        window.click("swap-languages", cx);
        assert_eq!(window.find("speak-source").label(), Some("Read aloud"));
        window.click("speak-source", cx);
    })
    .unwrap();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.update_window(popup, |_, window, cx| {
        view.update(cx, |popup, cx| {
            popup.replace(Ok(Some("New selection".into())), Instant::now(), window, cx)
        });
        window.render_frame(cx);
        assert_eq!(window.find("speak-source").label(), Some("Read aloud"));
        window.click("speak-source", cx);
    })
    .unwrap();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    cx.update_window(popup, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("speak-source").label(), Some("Stop"));
    })
    .unwrap();
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    cx.update_window(popup, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("speak-source").label(), Some("Read aloud"));
    })
    .unwrap();
}

#[gpui::test]
async fn window_menu_preserves_input_and_pin_returns_to_window(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let config = ConfigFile::with_directory(dir.path().to_owned());
    let host = Arc::new(FakePopupHost::default());
    let (handle, view, settings) =
        open_popup_with_host(None, config.clone(), vec![], host.clone(), true, cx).await;
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(view.read(cx).should_auto_dismiss(cx));
        assert!(!desktop::window_mode::dock_visible(cx));
        window.input("keep this text", cx);
        window.click("popup", cx);
        window.render_frame(cx);
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(settings.read(cx).popup_mode(), PopupMode::Window);
        assert!(!view.read(cx).should_auto_dismiss(cx));
        assert!(desktop::window_mode::dock_visible(cx));
        assert_eq!(
            view.read(cx).source.read(cx).value().as_ref(),
            "keep this text"
        );
        window.click("pin", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(settings.read(cx).popup_mode(), PopupMode::AlwaysOnTop);
        assert!(!desktop::window_mode::dock_visible(cx));
        let restored = cx.new(|cx| AppSettings::with_providers(config.clone(), vec![], cx));
        assert_eq!(restored.read(cx).popup_mode(), PopupMode::AlwaysOnTop);
        assert_eq!(restored.read(cx).pin_target(), PopupMode::Window);
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("pin", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(config.load()["popup"]["mode"], "window");
    assert_eq!(
        *host.mode_calls.lock().unwrap(),
        vec![
            (PopupMode::Window, false),
            (PopupMode::AlwaysOnTop, false),
            (PopupMode::Window, false)
        ]
    );
    cx.update_window(handle, |_, window, cx| {
        assert!(desktop::window_mode::dock_visible(cx));
        assert_eq!(
            view.read(cx).source.read(cx).value().as_ref(),
            "keep this text"
        );
        window.remove_window();
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!cx.update(|cx| desktop::window_mode::dock_visible(cx)));
}

#[gpui::test]
async fn restored_window_and_settings_share_dock_visibility(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let config = ConfigFile::with_directory(dir.path().to_owned());
    config
        .save_section(&["popup"], serde_json::json!({"pinned": true}))
        .unwrap();
    cx.update(|cx| {
        let legacy = cx.new(|cx| AppSettings::with_providers(config.clone(), vec![], cx));
        assert_eq!(legacy.read(cx).popup_mode(), PopupMode::AlwaysOnTop);
        assert_eq!(legacy.read(cx).pin_target(), PopupMode::Popup);
        legacy
            .update(cx, |settings, cx| {
                settings.set_popup_mode(PopupMode::Window, cx)
            })
            .unwrap();
    });
    let (handle, view, settings) = open_popup_with_host(
        None,
        config,
        vec![],
        Arc::new(FakePopupHost::default()),
        true,
        cx,
    )
    .await;
    cx.update_window(handle, |_, window, cx| {
        assert_eq!(settings.read(cx).popup_mode(), PopupMode::Window);
        assert!(desktop::window_mode::dock_visible(cx));
        window.render_frame(cx);
        window.click("settings", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let other = cx
        .windows()
        .into_iter()
        .find(|window| *window != handle)
        .unwrap();
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |popup, cx| {
            popup.set_mode(PopupMode::AlwaysOnTop, window, cx)
        });
        assert!(desktop::window_mode::dock_visible(cx));
        view.update(cx, |popup, cx| {
            popup.set_mode(PopupMode::Window, window, cx)
        });
    })
    .unwrap();
    cx.update_window(other, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        assert!(desktop::window_mode::dock_visible(cx));
        view.update(cx, |popup, cx| popup.set_mode(PopupMode::Popup, window, cx));
        assert!(view.read(cx).should_auto_dismiss(cx));
        assert!(!desktop::window_mode::dock_visible(cx));
    })
    .unwrap();
}

#[gpui::test]
async fn window_to_popup_ignores_stale_blur_then_closes_on_real_blur(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let host = Arc::new(FakePopupHost::default());
    let (handle, view, settings) = open_popup_with_host(
        None,
        ConfigFile::with_directory(dir.path().to_owned()),
        vec![],
        host.clone(),
        true,
        cx,
    )
    .await;
    let mut visual = gpui::VisualTestContext::from_window(handle, cx);
    cx.update_window(handle, |_, window, cx| {
        window.activate_window();
        view.update(cx, |popup, cx| popup.set_mode(PopupMode::Window, window, cx));
        window.render_frame(cx);
        window.click("popup", cx);
        window.render_frame(cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(settings.read(cx).popup_mode(), PopupMode::Popup));

    // AppKit has restored the key window before GPUI delivers the queued blur.
    *host.still_focused.lock().unwrap() = true;
    visual.deactivate_window();
    cx.run_until_parked();
    assert!(cx.windows().contains(&handle));
    cx.update_window(handle, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    *host.still_focused.lock().unwrap() = false;
    visual.deactivate_window();
    cx.run_until_parked();
    assert!(!cx.windows().contains(&handle));
}

#[gpui::test]
async fn only_popup_mode_closes_on_focus_loss(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (handle, view, _) = open_popup_with_host(
        None,
        ConfigFile::with_directory(dir.path().to_owned()),
        vec![],
        Arc::new(FakePopupHost::default()),
        true,
        cx,
    )
    .await;
    let mut visual = gpui::VisualTestContext::from_window(handle, cx);
    for mode in [PopupMode::Window, PopupMode::AlwaysOnTop, PopupMode::Popup] {
        cx.update_window(handle, |_, window, cx| {
            window.activate_window();
            view.update(cx, |popup, cx| popup.set_mode(mode, window, cx));
        })
        .unwrap();
        cx.run_until_parked();
        visual.deactivate_window();
        cx.run_until_parked();
        assert_eq!(cx.windows().contains(&handle), mode != PopupMode::Popup);
    }
}
