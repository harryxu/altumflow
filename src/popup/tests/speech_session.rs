use std::{cell::RefCell, rc::Rc};

use altumflow::speech::{
    Playback, SpeechBackend, SpeechCompletion, SpeechError, SpeechProvider, SpeechProviderId,
    SpeechRequest, SpeechSession,
    settings::{SpeechProviderSettings, SpeechSettingsChanged},
};
use gpui::{
    AnyView, AnyWindowHandle, App, Entity, TestAppContext, Window, prelude::*, test::TestWindowExt,
};

use super::{ConfigFile, Language, Popup, open_popup_with};

#[derive(Default)]
struct Trace {
    events: RefCell<Vec<&'static str>>,
    callbacks: RefCell<Vec<SpeechCompletion>>,
}

struct Probe(Rc<Trace>);

impl SpeechProviderSettings for Probe {
    fn provider(&self) -> SpeechProvider {
        SpeechProvider {
            id: SpeechProviderId("probe"),
            name: "Probe",
        }
    }

    fn open_panel(&self, _: SpeechSettingsChanged, _: &mut Window, _: &mut App) -> AnyView {
        unreachable!("This test only opens the translation popup")
    }

    fn open_session(&self, _: &App) -> Result<SpeechSession, SpeechError> {
        self.0.events.borrow_mut().push("open");
        Ok(SpeechSession::new(Engine(self.0.clone())))
    }
}

struct Engine(Rc<Trace>);

impl SpeechBackend for Engine {
    fn speak(&mut self, request: SpeechRequest, completion: SpeechCompletion) -> Box<dyn Playback> {
        assert_eq!(request.text, "unsubmitted");
        assert_eq!(request.language, Some(Language::English));
        self.0.events.borrow_mut().push("play");
        self.0.callbacks.borrow_mut().push(completion);
        Box::new(RecordingPlayback(self.0.clone()))
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.0.events.borrow_mut().push("drop");
    }
}

struct RecordingPlayback(Rc<Trace>);

impl Playback for RecordingPlayback {
    fn stop(self: Box<Self>) {
        self.0.events.borrow_mut().push("stop");
    }
}

async fn open_probe(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Popup>, Rc<Trace>) {
    let (handle, view, settings) =
        open_popup_with(Some(Language::English), ConfigFile::default(), vec![], cx).await;
    let trace = Rc::new(Trace::default());
    settings.update(cx, |settings, _| {
        settings.set_test_speech_provider(Rc::new(Probe(trace.clone())));
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("unsubmitted", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(trace.events.borrow().is_empty());
    (handle, view, trace)
}

fn toggle(handle: AnyWindowHandle, cx: &mut TestAppContext) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("speak-source", cx);
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui::test]
async fn speech_session_reuses_one_engine_and_stops_before_window_cleanup(cx: &mut TestAppContext) {
    let (handle, view, trace) = open_probe(cx).await;
    toggle(handle, cx);
    trace.callbacks.borrow_mut().remove(0)(Ok(()));
    cx.run_until_parked();
    toggle(handle, cx);
    toggle(handle, cx);
    toggle(handle, cx);
    // An old failure must not tear down the new playback.
    trace.callbacks.borrow_mut().remove(0)(Err(SpeechError::Runtime("Late failure.")));
    cx.run_until_parked();
    assert_eq!(
        *trace.events.borrow(),
        ["open", "play", "play", "stop", "play"]
    );

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("speak-source").label(), Some("Stop"));
        window.remove_window();
    })
    .unwrap();
    cx.run_until_parked();
    // Keep the popup entity and settings alive to catch resources retained past close.
    assert!(cx.update(|cx| view.read(cx).speech.session.is_none()));
    assert_eq!(
        *trace.events.borrow(),
        ["open", "play", "play", "stop", "play", "stop", "drop"]
    );
}

#[gpui::test]
async fn speech_session_retries_after_failure_and_releases_idle_engine_on_close(
    cx: &mut TestAppContext,
) {
    let (handle, view, trace) = open_probe(cx).await;
    toggle(handle, cx);
    trace.callbacks.borrow_mut().remove(0)(Err(SpeechError::Runtime("Device unavailable.")));
    cx.run_until_parked();
    assert_eq!(*trace.events.borrow(), ["open", "play", "drop"]);

    toggle(handle, cx);
    trace.callbacks.borrow_mut().remove(0)(Ok(()));
    cx.run_until_parked();
    assert!(cx.update(|cx| view.read(cx).speech.session.is_some()));
    cx.update_window(handle, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        *trace.events.borrow(),
        ["open", "play", "drop", "open", "play", "drop"]
    );
}

#[cfg(debug_assertions)]
#[gpui::test]
async fn speech_session_is_invalidated_when_the_model_is_removed(cx: &mut TestAppContext) {
    use super::AppSettings;

    let (popup, view, settings) = open_popup_with(None, ConfigFile::default(), vec![], cx).await;
    cx.update_window(popup, |_, window, cx| {
        window.render_frame(cx);
        window.input("hello", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(cx.update(|cx| AppSettings::open_speech(settings, cx)).await);
    let panel = cx.windows().into_iter().find(|w| *w != popup).unwrap();
    cx.update_window(panel, |_, window, cx| {
        window.render_frame(cx);
        window.click("speech-mock-model", cx);
        window.click("mock-model-toggle", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(popup, |_, window, cx| {
        window.render_frame(cx);
        assert!(view.read(cx).speech.session.is_none());
        window.click("speak-source", cx);
        assert!(view.read(cx).speech.session.is_some());
    })
    .unwrap();
    cx.update_window(panel, |_, window, cx| {
        window.click("mock-model-toggle", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(popup, |_, window, cx| {
        window.render_frame(cx);
        assert!(view.read(cx).speech.session.is_none());
        window.click("speak-source", cx);
        assert!(window.try_find("open-speech-settings").is_some());
    })
    .unwrap();
}
