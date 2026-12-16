use std::{cell::Cell, rc::Rc};

use crate::ConfigFile;
use crate::speech::{
    SpeechError, SpeechProvider, SpeechProviderId, SpeechSession,
    providers::mock::MockBackend,
    settings::{SpeechProviderSettings, SpeechSettingsChanged},
};
use gpui_kit::{
    AnyView, App, Context, Window,
    component::{
        ActiveTheme, Sizable,
        alert::Alert,
        button::Button,
        group_box::{GroupBox, GroupBoxVariants},
    },
    div,
    prelude::*,
    px,
};
use serde_json::{Value, json};

pub(crate) fn provider(config: ConfigFile, saved: &Value) -> Rc<dyn SpeechProviderSettings> {
    Rc::new(LocalModel {
        config,
        downloaded: Rc::new(Cell::new(
            saved["speech"]["mock-model"]["downloaded"]
                .as_bool()
                .unwrap_or_default(),
        )),
    })
}

#[derive(Clone)]
struct LocalModel {
    config: ConfigFile,
    downloaded: Rc<Cell<bool>>,
}

impl SpeechProviderSettings for LocalModel {
    fn provider(&self) -> SpeechProvider {
        SpeechProvider {
            id: SpeechProviderId("mock-model"),
            name: "Mock local model",
        }
    }

    fn open_panel(&self, changed: SpeechSettingsChanged, _: &mut Window, cx: &mut App) -> AnyView {
        cx.new(|_| ModelPanel {
            model: self.clone(),
            changed,
            save_failed: false,
        })
        .into()
    }

    fn open_session(&self, cx: &App) -> Result<SpeechSession, SpeechError> {
        if !self.downloaded.get() {
            return Err(SpeechError::Configuration(
                "Download the mock voice model in Speech settings.",
            ));
        }
        Ok(SpeechSession::new(MockBackend(
            cx.background_executor().clone(),
        )))
    }
}

struct ModelPanel {
    model: LocalModel,
    changed: SpeechSettingsChanged,
    save_failed: bool,
}

impl Render for ModelPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.model.downloaded.get();
        let toggle = Button::new("mock-model-toggle")
            .small()
            .outline()
            .label(if ready {
                "Remove model"
            } else {
                "Download model"
            })
            .on_click(cx.listener(|panel, _, _, cx| {
                let ready = !panel.model.downloaded.get();
                panel.model.downloaded.set(ready);
                panel.save_failed = panel
                    .model
                    .config
                    .save_section(&["speech", "mock-model"], json!({"downloaded": ready}))
                    .is_err();
                (panel.changed)(cx);
                cx.notify();
            }));
        let controls = div()
            .flex()
            .items_center()
            .justify_between()
            .child(if ready {
                "Model ready"
            } else {
                "No model installed"
            })
            .child(toggle);

        GroupBox::new()
            .id("mock-model-settings")
            .outline()
            .title("Voice model")
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child("Debug preview. No model is downloaded and playback is silent."),
                    )
                    .child(controls)
                    .when(self.save_failed, |group| {
                        group.child(Alert::warning(
                            "mock-model-save",
                            "Could not save the model state for next time.",
                        ))
                    }),
            )
    }
}
