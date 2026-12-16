use std::{cell::Cell, rc::Rc};

use altumflow::speech::{
    SpeechError, SpeechProvider, SpeechProviderId, SpeechSession,
    macos::MacosSpeechBackend,
    settings::{SpeechProviderSettings, SpeechSettingsChanged},
};
use gpui::{
    AnyView, App, Context, Window,
    component::{
        ActiveTheme, Sizable,
        alert::Alert,
        button::Button,
        group_box::{GroupBox, GroupBoxVariants},
        radio::{Radio, RadioGroup},
    },
    div,
    prelude::*,
    px,
};
use serde_json::{Value, json};

use super::ConfigFile;

pub(super) const ID: &str = "macos-speech";
const VOICE_SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.preference.universalaccess?SpokenContent";
const RATES: [(f32, &str); 3] = [(0.75, "Slow"), (1.0, "Normal"), (1.25, "Fast")];

pub(super) fn provider(config: ConfigFile, saved: &Value) -> Rc<dyn SpeechProviderSettings> {
    let saved_rate = saved["speech"][ID]["rate"].as_f64();
    let rate = RATES
        .iter()
        .position(|&(rate, _)| Some(f64::from(rate)) == saved_rate)
        .unwrap_or(1);
    Rc::new(MacosSpeech {
        config,
        rate: Rc::new(Cell::new(rate)),
    })
}

#[derive(Clone)]
struct MacosSpeech {
    config: ConfigFile,
    rate: Rc<Cell<usize>>,
}

impl SpeechProviderSettings for MacosSpeech {
    fn provider(&self) -> SpeechProvider {
        SpeechProvider {
            id: SpeechProviderId(ID),
            name: "macOS Speech",
        }
    }

    fn open_panel(&self, changed: SpeechSettingsChanged, _: &mut Window, cx: &mut App) -> AnyView {
        cx.new(|_| Panel {
            settings: self.clone(),
            changed,
            save_failed: false,
        })
        .into()
    }

    fn open_session(&self, _: &App) -> Result<SpeechSession, SpeechError> {
        let rate = RATES[self.rate.get()].0;
        Ok(SpeechSession::new(MacosSpeechBackend::new(rate)))
    }
}

struct Panel {
    settings: MacosSpeech,
    changed: SpeechSettingsChanged,
    save_failed: bool,
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rate =
            RadioGroup::horizontal("macos-speech-rate")
                .selected_index(Some(self.settings.rate.get()))
                .children(RATES.iter().map(|&(rate, label)| {
                    Radio::new(format!("macos-speech-rate-{rate}")).label(label)
                }))
                .on_change(cx.listener(|panel, &index: &usize, _, cx| {
                    if panel.settings.rate.replace(index) == index {
                        return;
                    }
                    panel.save_failed = panel
                        .settings
                        .config
                        .save_section(&["speech", ID], json!({"rate": RATES[index].0}))
                        .is_err();
                    (panel.changed)(cx);
                    cx.notify();
                }));

        GroupBox::new()
            .id("macos-speech-settings")
            .outline()
            .title("Speaking rate")
            .child(
                div().flex().flex_col().gap(px(10.))
                    .child(rate)
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child("macOS uses a local voice for the source language. Add voices in System Settings > Accessibility > Read & Speak (Spoken Content on older versions)."),
                    )
                    .child(
                        Button::new("macos-speech-open-settings")
                            .outline()
                            .small()
                            .self_start()
                            .label("Open Read & Speak Settings")
                            .on_click(|_, _, cx| cx.open_url(VOICE_SETTINGS_URL)),
                    )
                    .when(self.save_failed, |group| {
                        group.child(Alert::warning(
                            "macos-speech-save",
                            "Could not save the speaking rate for next time.",
                        ))
                    }),
            )
    }
}
