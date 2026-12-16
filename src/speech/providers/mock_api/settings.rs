use std::{cell::RefCell, rc::Rc};

use crate::ConfigFile;
use crate::speech::{
    SpeechError, SpeechProvider, SpeechProviderId, SpeechSession,
    providers::mock::MockBackend,
    settings::{SpeechProviderSettings, SpeechSettingsChanged},
};
use gpui_kit::{
    AnyView, App, Context, Entity, Window,
    component::{
        ActiveTheme, Sizable,
        button::Button,
        group_box::{GroupBox, GroupBoxVariants},
        input::{Input, InputState},
    },
    div,
    prelude::*,
    px,
};
use serde_json::{Value, json};

pub(crate) fn provider(config: ConfigFile, saved: &Value) -> Rc<dyn SpeechProviderSettings> {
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
