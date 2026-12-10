use std::sync::{Arc, Mutex};

use gpui::{TestAppContext, test::TestWindowExt};

use super::*;
use crate::translation::{Translation, TranslationBackend, TranslationError};

type Request = (String, Option<Language>, Language);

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

async fn open_popup(
    source_language: Option<Language>,
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Arc<RecordingBackend>) {
    let backend = Arc::new(RecordingBackend::default());
    let open = cx.update(|cx| {
        gpui::init(cx);
        Popup::bind_keys(cx);
        let settings = cx.new(|cx| AppSettings::for_test(backend.clone(), cx));
        Popup::open(
            Ok(None),
            Rc::new(Cell::new(size(px(520.), px(508.)))),
            Rc::new(Cell::new(PopupPreferences {
                source: source_language,
                target: Language::Chinese,
                expanded: [true; Provider::ALL.len()],
                pinned: false,
            })),
            settings,
            Instant::now(),
            false,
            cx,
        )
    });
    let (handle, _) = open.await.unwrap();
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
                .try_find(("provider-config-settings", Provider::Google.index()))
                .is_some()
        );
        assert!(
            window
                .try_find(("provider-config-settings", Provider::Bing.index()))
                .is_none()
        );
        window.click(("provider-config-settings", Provider::Google.index()), cx);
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
                .try_find(("provider-enabled", Provider::Google.index()))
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

    let open = cx.update(|cx| {
        gpui::init(cx);
        Popup::bind_keys(cx);
        let settings = cx.new(|cx| AppSettings::for_test(Arc::new(FailingBackend), cx));
        Popup::open(
            Ok(None),
            Rc::new(Cell::new(size(px(520.), px(508.)))),
            Rc::new(Cell::new(PopupPreferences {
                source: Some(Language::English),
                target: Language::Chinese,
                expanded: [true; Provider::ALL.len()],
                pinned: false,
            })),
            settings,
            Instant::now(),
            false,
            cx,
        )
    });
    let (handle, _) = open.await.unwrap();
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
                .try_find(("provider-config-settings", Provider::Bing.index()))
                .is_none()
        );
    })
    .unwrap();
}
