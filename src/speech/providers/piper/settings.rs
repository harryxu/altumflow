use std::{
    cell::OnceCell,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use super::{PiperBackend, VOICES, Voice, runtime};
use crate::speech::{
    SpeechError, SpeechProvider, SpeechProviderId, SpeechSession,
    settings::{SpeechProviderSettings, SpeechSettingsChanged},
};
use gpui_kit::{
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
pub(crate) struct PiperSettings {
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
            cx.subscribe(&downloads, move |panel, _, event: &Installed, cx| {
                if event.0 == Package::Runtime {
                    panel.setup = runtime::after_install();
                }
                changed(cx)
            })
            .detach();
            Panel {
                downloads,
                setup: engine_setup(),
            }
        })
        .into()
    }

    fn open_session(&self, _: &App) -> Result<SpeechSession, SpeechError> {
        let root = super::data_dir().ok_or(SpeechError::Configuration(
            "Cannot locate the Piper data folder.",
        ))?;
        if !super::installed(&root) {
            return Err(SpeechError::Configuration(
                "Install, update or repair Piper in Speech settings.",
            ));
        }
        Ok(SpeechSession::new(PiperBackend::new(root)?))
    }
}

struct Installed(Package);
impl EventEmitter<Installed> for Downloads {}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Package {
    Runtime,
    Voice(Voice),
}

struct Transfer {
    package: Package,
    pending_voice: Option<Voice>,
    cancel: Arc<AtomicBool>,
    bytes: u64,
}

impl Transfer {
    fn new(request: Package, runtime_missing: bool) -> Self {
        let (package, pending_voice) = match request {
            Package::Voice(voice) if runtime_missing => (Package::Runtime, Some(voice)),
            _ => (request, None),
        };
        Self {
            package,
            pending_voice,
            cancel: Arc::new(AtomicBool::new(false)),
            bytes: 0,
        }
    }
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
        let Some(root) = super::data_dir() else {
            return;
        };
        let missing = matches!(package, Package::Voice(_)) && runtime::missing(&root);
        let transfer = Transfer::new(package, missing);
        self.run(root, transfer, cx);
    }

    fn run(&mut self, root: PathBuf, transfer: Transfer, cx: &mut Context<Self>) {
        let package = transfer.package;
        let cancel = transfer.cancel.clone();
        self.active = Some(transfer);
        self.error = None;
        cx.notify();
        let (tx, rx) = async_channel::bounded(1);
        let work = cx.background_spawn(async move {
            let progress = |bytes| {
                let _ = tx.try_send(bytes);
            };
            let result = match package {
                Package::Runtime => runtime::install(&root, &cancel, progress),
                Package::Voice(voice) => voice.download(&root, &cancel, progress),
            };
            (root, result)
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
            let (root, result) = work.await;
            let _ = downloads.update(cx, |state, cx| {
                if result.is_ok() {
                    cx.emit(Installed(package));
                }
                if let Some(next) = state.finish(result) {
                    state.run(root, next, cx);
                    return;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn finish(&mut self, result: Result<(), String>) -> Option<Transfer> {
        let mut transfer = self.active.take()?;
        if transfer.cancel.load(Ordering::Relaxed) {
            return None;
        }
        if let Err(error) = result {
            self.error = Some(error);
            return None;
        }
        transfer.package = Package::Voice(transfer.pending_voice.take()?);
        transfer.bytes = 0;
        Some(transfer)
    }
}

fn engine_setup() -> (String, &'static str) {
    super::data_dir()
        .map(|root| runtime::setup(&root))
        .unwrap_or_default()
}

struct Panel {
    downloads: Entity<Downloads>,
    setup: (String, &'static str),
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(root) = super::data_dir() else {
            return Alert::warning("piper-path", "Cannot locate the Piper data folder.")
                .into_any_element();
        };
        let downloads = self.downloads.read(cx);
        let active = downloads.active.as_ref();
        let muted = cx.theme().muted_foreground;
        let action = |package: Package, id: String, label: &'static str| {
            let state = self.downloads.clone();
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
                    let (size, label) = match package {
                        Package::Runtime => (runtime::BYTES, "Installing Piper".to_owned()),
                        Package::Voice(v) => {
                            (Some(v.download_size()), format!("Downloading {}", v.name))
                        }
                    };
                    let fraction = size.map_or(0., |total| transfer.bytes as f32 / total as f32);
                    row.child(
                        progress
                            .loading(fraction == 0.)
                            .value(100. * fraction)
                            .accessibility_label(label),
                    )
                })
                .child(button)
        };

        let setup = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .when(!self.setup.0.is_empty(), |row| {
                row.child(self.setup.0.clone())
            })
            .when(!self.setup.1.is_empty(), |row| {
                row.child(action(
                    Package::Runtime,
                    "piper-install".into(),
                    self.setup.1,
                ))
            });
        #[cfg(not(native_piper))]
        let setup = setup.child(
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
                    .child(div().text_color(muted).child(runtime::INSTRUCTIONS))
                    .child(setup),
            );

        let rows = VOICES.into_iter().map(|voice| {
            let ready = voice.installed(&root);
            let status = if active.is_some_and(|t| t.pending_voice == Some(voice)) {
                "Waiting for Piper".to_owned()
            } else if ready {
                "Downloaded".to_owned()
            } else {
                format!("{:.1} MB", voice.download_size() as f64 / 1_000_000.)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn start(request: Package, runtime_missing: bool) -> Downloads {
        Downloads {
            active: Some(Transfer::new(request, runtime_missing)),
            error: None,
        }
    }

    #[test]
    fn first_download_installs_piper_then_only_the_requested_voice() {
        let request = Package::Voice(VOICES[2]);
        let mut downloads = start(request, true);
        let first = downloads.active.as_mut().unwrap();
        assert_eq!(first.package, Package::Runtime);
        first.bytes = 100;
        let next = downloads.finish(Ok(())).unwrap();
        assert_eq!(next.package, request);
        assert_eq!(next.bytes, 0);
        downloads.active = Some(next);
        assert!(downloads.finish(Ok(())).is_none());
    }

    #[test]
    fn existing_engine_and_manual_install_use_a_single_transfer() {
        for (request, missing) in [(Package::Voice(VOICES[0]), false), (Package::Runtime, true)] {
            let mut downloads = start(request, missing);
            assert_eq!(downloads.active.as_ref().unwrap().package, request);
            assert!(downloads.finish(Ok(())).is_none());
        }
    }

    #[test]
    fn failed_or_cancelled_install_does_not_start_the_voice() {
        let request = Package::Voice(VOICES[1]);
        let mut failed = start(request, true);
        assert!(failed.finish(Err("Install failed".into())).is_none());
        assert_eq!(failed.error.as_deref(), Some("Install failed"));

        let mut cancelled = start(request, true);
        let first = cancelled.active.as_ref().unwrap();
        first.cancel.store(true, Ordering::Relaxed);
        assert!(cancelled.finish(Ok(())).is_none());
        assert!(cancelled.error.is_none());
    }
}
