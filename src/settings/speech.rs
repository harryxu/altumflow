#[cfg(debug_assertions)]
mod mock;

use std::rc::Rc;

use altumflow::speech::{
    SpeechError, SpeechProvider, SpeechProviderId, SpeechSession,
    settings::{SpeechProviderSettings, SpeechSettings},
};
use gpui::{
    AnyElement, App, Context, EventEmitter, Window,
    component::{
        ActiveTheme,
        alert::Alert,
        group_box::{GroupBox, GroupBoxVariants},
        radio::{Radio, RadioGroup},
    },
    div,
    prelude::*,
    px,
};
use serde_json::{Value, json};

use super::{AppSettings, ConfigFile, SettingsWindow, matches_query};

pub(crate) struct SpeechChanged;
impl EventEmitter<SpeechChanged> for AppSettings {}

pub(super) struct SpeechPreferences {
    config: ConfigFile,
    providers: Vec<Rc<dyn SpeechProviderSettings>>,
    selected: Option<usize>,
    save_failed: bool,
}

impl SpeechPreferences {
    pub(super) fn load(config: ConfigFile, saved: &Value) -> Self {
        let providers: Vec<Rc<dyn SpeechProviderSettings>> = vec![
            #[cfg(debug_assertions)]
            mock::local_model(config.clone(), saved),
            #[cfg(debug_assertions)]
            mock::local_api(config.clone(), saved),
        ];
        let selected = saved["speech"]["provider"]
            .as_str()
            .and_then(|id| providers.iter().position(|p| p.provider().id.0 == id));
        Self {
            config,
            providers,
            selected,
            save_failed: false,
        }
    }

    pub(super) fn has_match(&self, query: &str) -> bool {
        matches_query(
            query,
            &["Speech", "Read aloud", "Voice", "Pronunciation", "TTS"],
        ) || self
            .providers
            .iter()
            .any(|p| matches_query(query, &[p.provider().name]))
    }
}

impl SpeechSettings for SpeechPreferences {
    fn providers(&self) -> Vec<SpeechProvider> {
        self.providers.iter().map(|p| p.provider()).collect()
    }

    fn select(&mut self, id: Option<SpeechProviderId>, _: &mut App) {
        self.selected = id.and_then(|id| self.providers.iter().position(|p| p.provider().id == id));
        let selected = self.selected().map(|p| p.provider().id.0);
        self.save_failed = self
            .config
            .save_section(&["speech"], json!({ "provider": selected }))
            .is_err();
    }

    fn selected(&self) -> Option<&dyn SpeechProviderSettings> {
        self.selected.map(|index| self.providers[index].as_ref())
    }
}

impl AppSettings {
    #[cfg(test)]
    pub(crate) fn set_test_speech_provider(&mut self, provider: Rc<dyn SpeechProviderSettings>) {
        self.speech.providers = vec![provider];
        self.speech.selected = Some(0);
    }

    pub(crate) fn open_speech_session(&self, cx: &App) -> Result<SpeechSession, SpeechError> {
        if self.speech.providers.is_empty() {
            return Err(SpeechError::Configuration(
                "No speech providers are available in this build.",
            ));
        }
        self.speech
            .selected()
            .ok_or(SpeechError::Configuration(
                "Select a speech provider in Settings.",
            ))?
            .open_session(cx)
    }
}

impl SettingsWindow {
    pub(super) fn render_speech(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let speech = &self.settings.read(cx).speech;
        let providers = speech.providers();
        if providers.is_empty() {
            return Alert::info(
                "speech-unavailable",
                "No speech providers are available in this build.",
            )
            .into_any_element();
        }
        let selected = speech.selected;
        let save_failed = speech.save_failed;
        if self.speech_panel.is_none()
            && let Some(index) = selected
        {
            let provider = speech.providers[index].clone();
            let settings = self.settings.downgrade();
            let changed = Rc::new(move |cx: &mut App| {
                let _ = settings.update(cx, |_, cx| cx.emit(SpeechChanged));
            });
            self.speech_panel = Some(provider.open_panel(changed, window, cx));
        }

        let choices = RadioGroup::vertical("speech-providers")
            .selected_index(Some(selected.map_or(0, |index| index + 1)))
            .child(Radio::new("speech-none").label("None"))
            .children(
                providers
                    .iter()
                    .map(|p| Radio::new(format!("speech-{}", p.id.0)).label(p.name)),
            )
            .on_change(cx.listener(move |view, &index: &usize, _, cx| {
                let selected = index.checked_sub(1);
                if selected == view.settings.read(cx).speech.selected {
                    return;
                }
                let id = selected.map(|i| providers[i].id);
                view.settings.update(cx, |settings, cx| {
                    settings.speech.select(id, cx);
                    cx.emit(SpeechChanged);
                    cx.notify();
                });
                view.speech_panel = None;
                cx.notify();
            }));

        let options = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child("Choose how to read source text aloud in the translation popup."),
            )
            .child(choices)
            .when(save_failed, |group| {
                group.child(Alert::warning(
                    "speech-save",
                    "Could not save the selection for next time.",
                ))
            });
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(
                GroupBox::new()
                    .id("speech-provider")
                    .outline()
                    .title("Speech provider")
                    .child(options),
            )
            .children(self.speech_panel.clone())
            .into_any_element()
    }
}
