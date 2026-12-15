use std::mem;

use altumflow::speech::{Playback, SpeechError, SpeechRequest};
use gpui::{
    AnyElement, Context, Task,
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

#[derive(Default)]
pub(super) enum SpeechState {
    #[default]
    Idle,
    Playing {
        playback: Box<dyn Playback>,
        listener: Task<()>,
    },
    Failed(SpeechError),
}

impl Popup {
    pub(super) fn stop_speech(&mut self) {
        if let SpeechState::Playing { playback, listener } = mem::take(&mut self.speech) {
            drop(listener);
            playback.stop();
        }
    }

    fn toggle_speech(&mut self, cx: &mut Context<Self>) {
        if matches!(self.speech, SpeechState::Playing { .. }) {
            self.stop_speech();
            cx.notify();
            return;
        }
        let text = self.source.read(cx).value();
        if text.trim().is_empty() {
            return;
        }
        let backend = match self.settings.read(cx).speech_backend(cx) {
            Ok(backend) => backend,
            Err(error) => {
                self.speech = SpeechState::Failed(error);
                cx.notify();
                return;
            }
        };
        let request = SpeechRequest {
            text: text.to_string(),
            language: self.workflow.source_language(),
            voice: None,
            rate: None,
        };
        // Each playback owns its listener. A stopped request cannot finish a later one.
        let (done, result) = async_channel::bounded(1);
        let playback = backend.speak(
            request,
            Box::new(move |outcome| {
                let _ = done.try_send(outcome);
            }),
        );
        let listener = cx.spawn(async move |popup, cx| {
            let outcome = result
                .recv()
                .await
                .unwrap_or(Err(SpeechError::Runtime("Playback interrupted.")));
            let _ = popup.update(cx, |popup, cx| {
                popup.speech = match outcome {
                    Ok(()) => SpeechState::Idle,
                    Err(error) => SpeechState::Failed(error),
                };
                cx.notify();
            });
        });
        self.speech = SpeechState::Playing { playback, listener };
        cx.notify();
    }

    pub(super) fn speech_button(&self, text: &str, cx: &Context<Self>) -> Button {
        let (icon, label) = match self.speech {
            SpeechState::Playing { .. } => (IconName::Square, "Stop"),
            _ => (IconName::Volume2, "Read aloud"),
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
        match self.speech {
            SpeechState::Failed(SpeechError::Configuration(reason)) => Some(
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
            SpeechState::Failed(SpeechError::Runtime(reason)) => {
                Some(Alert::error("speech-error", reason).into_any_element())
            }
            _ => None,
        }
    }
}
