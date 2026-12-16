mod edge;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(debug_assertions)]
mod mock;
mod piper;

use std::rc::Rc;

use altumflow::speech::{
    SpeechError, SpeechProvider, SpeechProviderId, SpeechSession,
    settings::{SpeechProviderSettings, SpeechSettings},
};
use gpui::{
    AnyElement, App, Context, EventEmitter, Window,
    component::{
        IndexPath,
        alert::Alert,
        group_box::{GroupBox, GroupBoxVariants},
        select::{Select, SelectEvent, SelectState},
    },
    div,
    prelude::*,
    px,
};
use serde_json::{Value, json};

use super::{AppSettings, ConfigFile, SettingsWindow, matches_query};
use crate::ui::SelectOption;

pub(super) type ProviderSelect = SelectState<Vec<SelectOption<Option<SpeechProviderId>>>>;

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
            #[cfg(target_os = "macos")]
            macos::provider(config.clone(), saved),
            Rc::new(piper::PiperSettings::default()),
            edge::provider(config.clone(), saved),
            #[cfg(debug_assertions)]
            mock::local_model(config.clone(), saved),
            #[cfg(debug_assertions)]
            mock::local_api(config.clone(), saved),
        ];
        // An explicit null means the user chose None. Only default a missing key.
        let id = match saved["speech"].get("provider") {
            Some(value) => value.as_str(),
            #[cfg(target_os = "macos")]
            None => Some(macos::ID),
            #[cfg(not(target_os = "macos"))]
            None => None,
        };
        let selected = id.and_then(|id| providers.iter().position(|p| p.provider().id.0 == id));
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

        let select = self.speech_select.get_or_insert_with(|| {
            let mut items = vec![SelectOption {
                label: "None",
                value: None,
            }];
            items.extend(providers.into_iter().map(|provider| SelectOption {
                label: provider.name,
                value: Some(provider.id),
            }));
            let index = IndexPath::new(selected.map_or(0, |i| i + 1));
            let state = cx.new(|cx| SelectState::new(items, Some(index), window, cx));
            cx.subscribe(&state, |view, _, event, cx| {
                let SelectEvent::Confirm(Some(id)) = event else {
                    return;
                };
                let current = view.settings.read(cx).speech.selected();
                if current.map(|p| p.provider().id) == *id {
                    return;
                }
                view.settings.update(cx, |settings, cx| {
                    settings.speech.select(*id, cx);
                    cx.emit(SpeechChanged);
                    cx.notify();
                });
                view.speech_panel = None;
                cx.notify();
            })
            .detach();
            state
        });
        let choices = Select::new(select)
            .id("speech-providers")
            .accessibility_label("Speech provider");

        let options =
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_defaults_only_when_the_provider_key_is_absent() {
        let selected = |saved: Value| {
            SpeechPreferences::load(ConfigFile::default(), &saved)
                .selected()
                .map(|provider| provider.provider().id.0)
        };
        let default = if cfg!(target_os = "macos") {
            Some("macos-speech")
        } else {
            None
        };
        assert_eq!(selected(Value::Null), default);
        assert_eq!(
            selected(json!({"speech": {"macos-speech": {"rate": 0.75}}})),
            default
        );
        assert_eq!(selected(json!({"speech": {"provider": null}})), None);
        assert_eq!(
            selected(json!({"speech": {"provider": "unavailable"}})),
            None
        );
    }
}
