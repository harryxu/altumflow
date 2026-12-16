use std::{cell::RefCell, collections::HashMap, rc::Rc};

use altumflow::{
    Language,
    speech::{
        SpeechError, SpeechProvider, SpeechProviderId, SpeechSession,
        edge::{self, EdgeBackend, voices},
        settings::{SpeechProviderSettings, SpeechSettingsChanged},
    },
};
use gpui::{
    AnyView, App, Context, Entity, SharedString, Window,
    component::{
        ActiveTheme, IndexPath, Sizable,
        alert::Alert,
        button::Button,
        group_box::{GroupBox, GroupBoxVariants},
        radio::{Radio, RadioGroup},
        searchable_list::SearchableListItem,
        select::{Select, SelectEvent, SelectState},
    },
    div,
    prelude::*,
    px,
};
use serde_json::{Value, json};

use super::ConfigFile;

const ID: &str = "edge-tts";
const RATES: [(f32, &str); 3] = [(0.75, "Slow"), (1., "Normal"), (1.25, "Fast")];

struct Preferences {
    selected: HashMap<Language, String>,
    rate: usize,
    catalog: Vec<String>,
}

#[derive(Clone)]
struct EdgeSettings {
    config: ConfigFile,
    prefs: Rc<RefCell<Preferences>>,
}

pub(super) fn provider(config: ConfigFile, saved: &Value) -> Rc<dyn SpeechProviderSettings> {
    let settings = &saved["speech"][ID];
    let rate = RATES
        .iter()
        .position(|&(r, _)| Some(f64::from(r)) == settings["rate"].as_f64())
        .unwrap_or(1);
    let selected = Language::ALL
        .into_iter()
        .map(|language| {
            let id = settings["voices"][language.name()]
                .as_str()
                .filter(|id| voices::matches(language, id))
                .unwrap_or(voices::built_in(language)[0]);
            (language, id.to_owned())
        })
        .collect();
    Rc::new(EdgeSettings {
        config,
        prefs: Rc::new(RefCell::new(Preferences {
            selected,
            rate,
            catalog: vec![],
        })),
    })
}

impl SpeechProviderSettings for EdgeSettings {
    fn provider(&self) -> SpeechProvider {
        SpeechProvider {
            id: SpeechProviderId(ID),
            name: "Microsoft Edge TTS",
        }
    }

    fn open_session(&self, _: &App) -> Result<SpeechSession, SpeechError> {
        let prefs = self.prefs.borrow();
        Ok(SpeechSession::new(EdgeBackend::new(
            prefs.selected.clone(),
            RATES[prefs.rate].0,
        )?))
    }

    fn open_panel(&self, changed: SpeechSettingsChanged, _: &mut Window, cx: &mut App) -> AnyView {
        cx.new(|_| Panel {
            settings: self.clone(),
            changed,
            selectors: vec![],
            loading: false,
            refresh_failed: false,
            save_failed: false,
        })
        .into()
    }
}

#[derive(Clone)]
struct VoiceOption(String);

impl SearchableListItem for VoiceOption {
    type Value = String;
    fn title(&self) -> SharedString {
        let (locale, name) = self.0.rsplit_once('-').unwrap();
        format!("{} ({locale})", name.trim_end_matches("Neural")).into()
    }
    fn value(&self) -> &String {
        &self.0
    }
}

type VoiceSelect = Entity<SelectState<Vec<VoiceOption>>>;

struct Panel {
    settings: EdgeSettings,
    changed: SpeechSettingsChanged,
    selectors: Vec<(Language, VoiceSelect)>,
    loading: bool,
    refresh_failed: bool,
    save_failed: bool,
}

impl Panel {
    fn save(&mut self, cx: &mut Context<Self>) {
        let values = {
            let prefs = self.settings.prefs.borrow();
            let voices: Value = prefs
                .selected
                .iter()
                .map(|(language, id)| (language.name().to_owned(), json!(id)))
                .collect();
            json!({"rate":RATES[prefs.rate].0, "voices":voices})
        };
        self.save_failed = self
            .settings
            .config
            .save_section(&["speech", ID], values)
            .is_err();
        (self.changed)(cx);
        cx.notify();
    }

    fn selector(
        &self,
        language: Language,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> VoiceSelect {
        let prefs = self.settings.prefs.borrow();
        let current = &prefs.selected[&language];
        let mut ids: Vec<_> = prefs
            .catalog
            .iter()
            .filter(|v| voices::matches(language, v))
            .cloned()
            .collect();
        if ids.is_empty() {
            ids.extend(voices::built_in(language).map(String::from));
        }
        if !ids.contains(current) {
            ids.push(current.clone());
        }
        let index = ids.iter().position(|id| id == current).map(IndexPath::new);
        let items: Vec<_> = ids.into_iter().map(VoiceOption).collect();
        let state = cx.new(|cx| SelectState::new(items, index, window, cx));
        cx.subscribe(&state, move |panel, _, event, cx| {
            let SelectEvent::Confirm(Some(id)) = event else {
                return;
            };
            if panel.settings.prefs.borrow().selected[&language] != *id {
                panel
                    .settings
                    .prefs
                    .borrow_mut()
                    .selected
                    .insert(language, id.clone());
                panel.save(cx);
            }
        })
        .detach();
        state
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        self.refresh_failed = false;
        cx.notify();
        let worker = cx.background_spawn(edge::fetch_voices());
        cx.spawn(async move |panel, cx| {
            let mut voices = worker.await.unwrap_or_default();
            voices.retain(|id| Language::ALL.iter().any(|&lang| voices::matches(lang, id)));
            voices.sort();
            voices.dedup();
            let _ = panel.update(cx, |panel, cx| {
                panel.loading = false;
                panel.refresh_failed = voices.is_empty();
                if !panel.refresh_failed {
                    panel.settings.prefs.borrow_mut().catalog = voices;
                    panel.selectors.clear();
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.selectors.is_empty() {
            self.selectors = Language::ALL
                .into_iter()
                .map(|lang| (lang, self.selector(lang, window, cx)))
                .collect();
        }
        let rate = RadioGroup::horizontal("edge-rate")
            .selected_index(Some(self.settings.prefs.borrow().rate))
            .children(
                RATES
                    .iter()
                    .map(|&(rate, label)| Radio::new(format!("edge-rate-{rate}")).label(label)),
            )
            .on_change(cx.listener(|panel, &index: &usize, _, cx| {
                if panel.settings.prefs.borrow().rate != index {
                    panel.settings.prefs.borrow_mut().rate = index;
                    panel.save(cx);
                }
            }));
        let rows = self.selectors.iter().map(|(lang, state)| {
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(div().w(px(80.)).child(lang.name()))
                .child(
                    div().flex_1().min_w_0().child(
                        Select::new(state)
                            .id(format!("edge-voice-{}", lang.name()))
                            .accessibility_label(format!("{} voice", lang.name())),
                    ),
                )
        });
        let refresh = Button::new("edge-refresh")
            .outline()
            .small()
            .self_start()
            .label("Refresh voice list")
            .loading(self.loading)
            .on_click(cx.listener(|panel, _, _, cx| panel.refresh(cx)));
        div().flex().flex_col().gap(px(16.))
            .child(div().text_color(cx.theme().muted_foreground)
                .child("When you click Read aloud, Altumflow sends the source text to Microsoft for speech synthesis."))
            .child(GroupBox::new().id("edge-speed").outline().title("Speaking rate").child(rate))
            .child(GroupBox::new().id("edge-voices").outline().title("Voices").child(
                div().flex().flex_col().gap(px(10.)).children(rows)
                    .child(refresh)
                    .when(self.refresh_failed, |group| group.child(Alert::warning("edge-refresh-error","Could not refresh voices. You can still use the current list.")))
            ))
            .when(self.save_failed, |group| group.child(Alert::warning("edge-save","Could not save Edge TTS settings for next time.")))
    }
}
