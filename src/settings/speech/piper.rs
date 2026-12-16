use std::{
    cell::OnceCell,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use altumflow::speech::{
    SpeechError, SpeechProvider, SpeechProviderId, SpeechSession,
    piper::{self, PiperBackend, VOICES, Voice},
    settings::{SpeechProviderSettings, SpeechSettingsChanged},
};
use gpui::{
    AnyView, App, Context, Entity, EventEmitter, Window,
    base::Disableable,
    component::{
        ActiveTheme, Sizable,
        alert::Alert,
        button::{Button, ButtonVariants},
        group_box::{GroupBox, GroupBoxVariants},
        progress::Progress,
    },
    div,
    prelude::*,
    px,
};

#[derive(Default)]
pub(super) struct PiperSettings {
    downloads: OnceCell<Entity<Downloads>>,
}

impl SpeechProviderSettings for PiperSettings {
    fn provider(&self) -> SpeechProvider {
        SpeechProvider {
            id: SpeechProviderId("piper"),
            name: "Piper",
        }
    }

    fn open_panel(&self, changed: SpeechSettingsChanged, _: &mut Window, cx: &mut App) -> AnyView {
        // Downloads survive closing Settings, while the view and callback are window-scoped.
        let downloads = self
            .downloads
            .get_or_init(|| cx.new(|_| Downloads::default()))
            .clone();
        cx.new(|cx: &mut Context<Panel>| {
            cx.observe(&downloads, |_, _, cx| cx.notify()).detach();
            cx.subscribe(&downloads, move |_, _, _: &Installed, cx| changed(cx))
                .detach();
            Panel(downloads)
        })
        .into()
    }

    fn open_session(&self, _: &App) -> Result<SpeechSession, SpeechError> {
        let root = piper::data_dir().ok_or(SpeechError::Configuration(
            "Cannot locate the Piper data folder.",
        ))?;
        if !piper::installed(&root) {
            return Err(SpeechError::Configuration(
                "Install Piper in Speech settings.",
            ));
        }
        Ok(SpeechSession::new(PiperBackend::new(root)?))
    }
}

struct Installed;
impl EventEmitter<Installed> for Downloads {}

#[derive(Clone, Copy, PartialEq)]
enum Package {
    Runtime,
    Voice(Voice),
}

struct Transfer {
    package: Package,
    cancel: Arc<AtomicBool>,
    bytes: u64,
}

#[derive(Default)]
struct Downloads {
    active: Option<Transfer>,
    error: Option<String>,
}

impl Drop for Downloads {
    fn drop(&mut self) {
        if let Some(transfer) = &self.active {
            transfer.cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl Downloads {
    fn start(&mut self, package: Package, cx: &mut Context<Self>) {
        if self.active.is_some() {
            return;
        }
        let Some(root) = piper::data_dir() else {
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.active = Some(Transfer {
            package,
            cancel: cancel.clone(),
            bytes: 0,
        });
        self.error = None;
        cx.notify();
        let (tx, rx) = async_channel::bounded(1);
        let work = cx.background_spawn(async move {
            match package {
                Package::Runtime => piper::install(&root, &cancel),
                Package::Voice(voice) => voice.download(&root, &cancel, |bytes| {
                    let _ = tx.try_send(bytes);
                }),
            }
        });
        cx.spawn(async move |downloads, cx| {
            while let Ok(bytes) = rx.recv().await {
                let _ = downloads.update(cx, |state, cx| {
                    if let Some(transfer) = &mut state.active {
                        transfer.bytes = bytes;
                        cx.notify();
                    }
                });
            }
            let result = work.await;
            let _ = downloads.update(cx, |state, cx| {
                let cancelled = state
                    .active
                    .take()
                    .is_some_and(|t| t.cancel.load(Ordering::Relaxed));
                match result {
                    Ok(()) => cx.emit(Installed),
                    Err(error) if !cancelled => state.error = Some(error),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
}

struct Panel(Entity<Downloads>);

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(root) = piper::data_dir() else {
            return Alert::warning("piper-path", "Cannot locate the Piper data folder.")
                .into_any_element();
        };
        let downloads = self.0.read(cx);
        let active = downloads.active.as_ref();
        let muted = cx.theme().muted_foreground;
        let action = |package: Package, id: String, label: &'static str| {
            let state = self.0.clone();
            let current = active.filter(|t| t.package == package);
            let title = if current.is_some() { "Cancel" } else { label };
            let button = Button::new(id)
                .small()
                .outline()
                .label(title)
                .accessibility_label(match package {
                    Package::Voice(voice) => format!("{title} {} voice", voice.language.name()),
                    Package::Runtime => title.to_owned(),
                })
                .disabled(active.is_some() && current.is_none())
                .on_click(move |_, _, cx| {
                    state.update(cx, |state, cx| {
                        if let Some(transfer) = &state.active {
                            transfer.cancel.store(true, Ordering::Relaxed);
                        } else {
                            state.start(package, cx);
                        }
                    });
                });
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .when_some(current, |row, transfer| {
                    let progress = Progress::new("piper-progress").w(px(64.)).small();
                    row.child(match package {
                        Package::Runtime => progress
                            .loading(true)
                            .accessibility_label("Installing Piper"),
                        Package::Voice(v) => progress
                            .loading(transfer.bytes == 0)
                            .value(transfer.bytes as f32 * 100. / v.bytes as f32)
                            .accessibility_label(format!("Downloading {}", v.name)),
                    })
                })
                .child(button)
        };

        let installed = piper::installed(&root);
        let instructions = if cfg!(target_os = "linux") {
            "Piper reads text locally. Installation uses uv to set up Python and Piper. Playback requires PortAudio."
        } else {
            "Piper reads text locally. Installation uses uv to set up Python and Piper."
        };
        let setup = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .when(installed, |row| row.child("Installed"))
            .child(action(
                Package::Runtime,
                "piper-install".into(),
                if installed {
                    "Reinstall"
                } else {
                    "Install Piper"
                },
            ))
            .child(
                Button::new("piper-uv")
                    .link()
                    .small()
                    .label("Get uv")
                    .on_click(|_, _, cx| {
                        cx.open_url("https://docs.astral.sh/uv/getting-started/installation/")
                    }),
            );
        let runtime = GroupBox::new()
            .id("piper-runtime")
            .outline()
            .title("Piper engine")
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(div().text_color(muted).child(instructions))
                    .child(setup),
            );

        let rows = VOICES.into_iter().map(|voice| {
            let ready = voice.installed(&root);
            let status = if ready {
                "Downloaded".to_owned()
            } else {
                format!("{:.1} MB", voice.bytes as f64 / 1_000_000.)
            };
            let card = Button::new(format!("piper-card-{}", voice.id))
                .link()
                .small()
                .label(voice.name)
                .accessibility_label(format!("{} voice license", voice.language.name()))
                .on_click(move |_, _, cx| cx.open_url(&voice.card_url()));
            let details = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(card)
                .child(div().text_sm().text_color(muted).child(status));
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(voice.language.name())
                        .child(details),
                )
                .child(action(
                    Package::Voice(voice),
                    format!("piper-download-{}", voice.id),
                    if ready { "Re-download" } else { "Download" },
                ))
        });
        let help = "Download a voice for each source language you use. Select a voice name to review its license.";
        let voices = GroupBox::new()
            .id("piper-voices")
            .outline()
            .title("Voices")
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(div().text_color(muted).child(help))
                    .children(rows),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(runtime)
            .when_some(downloads.error.clone(), |col, error| {
                col.child(Alert::warning("piper-error", error))
            })
            .child(voices)
            .into_any_element()
    }
}
