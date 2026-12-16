//! Debug-only providers. Simulate setup and playback without network or audio access.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use altumflow::speech::{
    Playback, SpeechBackend, SpeechCompletion, SpeechError, SpeechProvider, SpeechProviderId,
    SpeechRequest, SpeechSession,
    settings::{SpeechProviderSettings, SpeechSettingsChanged},
};
use gpui::{
    AnyView, App, BackgroundExecutor, Context, Entity, Task, Window,
    component::{
        ActiveTheme, Sizable,
        alert::Alert,
        button::Button,
        group_box::{GroupBox, GroupBoxVariants},
        input::{Input, InputState},
    },
    div,
    prelude::*,
    px,
};
use serde_json::{Value, json};

use super::ConfigFile;

pub(super) fn local_model(config: ConfigFile, saved: &Value) -> Rc<dyn SpeechProviderSettings> {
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

pub(super) fn local_api(config: ConfigFile, saved: &Value) -> Rc<dyn SpeechProviderSettings> {
    Rc::new(LocalApi {
        config,
        endpoint: Rc::new(RefCell::new(
            saved["speech"]["mock-api"]["endpoint"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
        )),
    })
}

#[derive(Clone)]
struct LocalApi {
    config: ConfigFile,
    endpoint: Rc<RefCell<String>>,
}

impl SpeechProviderSettings for LocalApi {
    fn provider(&self) -> SpeechProvider {
        SpeechProvider {
            id: SpeechProviderId("mock-api"),
            name: "Mock local API",
        }
    }

    fn open_panel(
        &self,
        changed: SpeechSettingsChanged,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyView {
        cx.new(|cx| ApiPanel {
            provider: self.clone(),
            changed,
            input: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("http://localhost:8080")
                    .default_value(self.endpoint.borrow().clone())
            }),
            status: None,
        })
        .into()
    }

    fn open_session(&self, cx: &App) -> Result<SpeechSession, SpeechError> {
        if !valid_endpoint(&self.endpoint.borrow()) {
            return Err(SpeechError::Configuration(
                "Save a local API URL in Speech settings.",
            ));
        }
        Ok(SpeechSession::new(MockBackend(
            cx.background_executor().clone(),
        )))
    }
}

fn valid_endpoint(value: &str) -> bool {
    url::Url::parse(value).is_ok_and(|url| {
        url.scheme() == "http"
            && url.host_str() == Some("localhost")
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
    })
}

struct ApiPanel {
    provider: LocalApi,
    changed: SpeechSettingsChanged,
    input: Entity<InputState>,
    status: Option<&'static str>,
}

impl ApiPanel {
    fn save(&self, cx: &mut App) -> &'static str {
        let value = self.input.read(cx).value().trim().to_owned();
        if !valid_endpoint(&value) {
            return "Enter a local URL such as http://localhost:8080.";
        }
        if *self.provider.endpoint.borrow() != value {
            *self.provider.endpoint.borrow_mut() = value.clone();
            (self.changed)(cx);
        }
        match self
            .provider
            .config
            .save_section(&["speech", "mock-api"], json!({"endpoint": value}))
        {
            Ok(()) => "URL saved.",
            Err(_) => "Could not save the URL for next time.",
        }
    }
}

impl Render for ApiPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        GroupBox::new()
            .id("mock-api-settings")
            .outline()
            .title("Local API URL")
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child("Debug preview. Playback is silent and no requests are sent."),
                    )
                    .child(
                        Input::new(&self.input)
                            .id("mock-endpoint")
                            .aria_label("Local API URL"),
                    )
                    .child(
                        Button::new("mock-api-save")
                            .small()
                            .outline()
                            .label("Save URL")
                            .on_click(cx.listener(|panel, _, _, cx| {
                                panel.status = Some(panel.save(cx));
                                cx.notify();
                            })),
                    )
                    .children(self.status),
            )
    }
}

struct MockBackend(BackgroundExecutor);

impl SpeechBackend for MockBackend {
    fn speak(&mut self, request: SpeechRequest, completion: SpeechCompletion) -> Box<dyn Playback> {
        let duration =
            Duration::from_millis(1500 + 60 * request.text.chars().take(50).count() as u64);
        let timer = self.0.timer(duration);
        Box::new(MockPlayback(self.0.spawn(async move {
            timer.await;
            completion(Ok(()));
        })))
    }
}

struct MockPlayback(Task<()>);

impl Playback for MockPlayback {
    fn stop(self: Box<Self>) {
        drop(self.0);
    }
}
