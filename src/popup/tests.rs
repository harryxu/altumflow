use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::{Arc, Mutex},
};

use gpui::{AnyElement, App, Context, TestAppContext, Window, div, test::TestWindowExt};

use super::*;
use crate::{
    settings::{ProviderPanel, ProviderSettings, SettingsWindow},
    translation::{
        ProviderId, Translation, TranslationBackend, TranslationError, TranslationProvider,
        UnconfiguredBackend,
    },
};

type Request = (String, Option<Language>, Language);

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

async fn open_popup_with(
    source_language: Option<Language>,
    config: ConfigFile,
    providers: Vec<Rc<dyn ProviderSettings>>,
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<Popup>, Entity<AppSettings>) {
    let (settings, open) = cx.update(|cx| {
        gpui::init(cx);
        Popup::bind_keys(cx);
        let settings = cx.new(|cx| AppSettings::with_providers(config, providers, cx));
        let open = Popup::open(
            Ok(None),
            Rc::new(Cell::new(size(px(520.), px(508.)))),
            Rc::new(RefCell::new(PopupPreferences {
                source: source_language,
                target: Language::Chinese,
                expanded: HashMap::new(),
                pinned: false,
            })),
            settings.clone(),
            Instant::now(),
            false,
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

    let (handle, view, _) =
        open_popup_with(Some(Language::English), config.clone(), providers, cx).await;
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |popup, cx| {
            popup.set_provider_expanded(STUB_READY, false, window, cx);
            popup.set_pinned(true, cx);
        });
    })
    .unwrap();

    let reloaded = PopupPreferences::load(&config, &[STUB_READY]);
    assert!(!reloaded.is_expanded(STUB_READY));
    assert!(reloaded.pinned);

    let _ = std::fs::remove_dir_all(dir);
}
