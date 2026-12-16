use altumflow::speech::{SpeechError, SpeechRequest, SpeechSession};
use gpui::{
    AnyElement, Context, Subscription, Task, Window,
    assets::IconName,
    base::Disableable,
    component::{
        Sizable,
        alert::Alert,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::*,
    px,
};

use super::{AppSettings, Popup};

pub(super) struct SpeechState {
    listener: Option<Task<()>>,
    pub(super) session: Option<SpeechSession>,
    error: Option<SpeechError>,
    _window_closed: Subscription,
}

impl SpeechState {
    pub(super) fn new(window: &Window, cx: &Context<Popup>) -> Self {
        // The view can outlive its window if another owner retains the entity.
        let id = window.window_handle().window_id();
        let popup = cx.weak_entity();
        let window_closed = cx.on_window_closed(move |cx, closed| {
            if closed == id {
                let _ = popup.update(cx, |popup, _| popup.speech.reset());
            }
        });
        Self {
            session: None,
            listener: None,
            error: None,
            _window_closed: window_closed,
        }
    }

    pub(super) fn reset(&mut self) {
        self.listener = None;
        self.session = None;
        self.error = None;
    }
}

impl Popup {
    pub(super) fn stop_speech(&mut self) {
        self.speech.listener = None;
        if let Some(session) = &mut self.speech.session {
            session.stop();
        }
        self.speech.error = None;
    }

    fn toggle_speech(&mut self, cx: &mut Context<Self>) {
        if self.speech.listener.is_some() {
            self.stop_speech();
            cx.notify();
            return;
        }
        let text = self.source.read(cx).value();
        if text.trim().is_empty() {
            return;
        }
        let session = match &mut self.speech.session {
            Some(session) => session,
            slot @ None => match self.settings.read(cx).open_speech_session(cx) {
                Ok(session) => slot.insert(session),
                Err(error) => {
                    self.speech.error = Some(error);
                    cx.notify();
                    return;
                }
            },
        };
        self.speech.error = None;
        let result = session.speak(SpeechRequest {
            text: text.to_string(),
            language: self.workflow.source_language(),
            voice: None,
            rate: None,
        });
        self.speech.listener = Some(cx.spawn(async move |popup, cx| {
            let outcome = result.await;
            let _ = popup.update(cx, |popup, cx| {
                popup.speech.listener = None;
                if let Some(session) = &mut popup.speech.session {
                    session.finish();
                }
                if let Err(error) = outcome {
                    // Retry from a fresh engine on the next explicit click.
                    popup.speech.session = None;
                    popup.speech.error = Some(error);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn speech_button(&self, text: &str, cx: &Context<Self>) -> Button {
        let (icon, label) = if self.speech.listener.is_some() {
            (IconName::Square, "Stop")
        } else {
            (IconName::Volume2, "Read aloud")
        };
        Button::new("speak-source")
            .icon(icon)
            .ghost()
            .xsmall()
            .accessibility_label(label)
            .tooltip(label)
            .disabled(text.trim().is_empty())
            .on_click(cx.listener(|popup, _, _, cx| popup.toggle_speech(cx)))
    }

    pub(super) fn speech_error(&self, cx: &Context<Self>) -> Option<AnyElement> {
        match self.speech.error {
            Some(SpeechError::Configuration(reason)) => Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .mt(px(6.))
                    .child(
                        Alert::warning("speech-configuration", reason)
                            .title("Speech is not configured"),
                    )
                    .child(
                        div().flex().justify_end().child(
                            Button::new("open-speech-settings")
                                .small()
                                .outline()
                                .label("Speech settings")
                                .on_click(cx.listener(|popup, _, _, cx| {
                                    // Keep the unsubmitted text available while the user configures speech.
                                    AppSettings::open_speech(popup.settings.clone(), cx).detach();
                                    popup.stop_speech();
                                    cx.notify();
                                })),
                        ),
                    )
                    .into_any_element(),
            ),
            Some(SpeechError::Runtime(reason)) => {
                Some(Alert::error("speech-error", reason).into_any_element())
            }
            _ => None,
        }
    }
}
