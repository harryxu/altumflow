use std::{
    cell::OnceCell,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use super::{EngineSetup, EngineStatus, PiperBackend, VOICES, Voice, runtime};
use crate::speech::{
    SpeechError, SpeechProvider, SpeechProviderId, SpeechSession,
    settings::{SpeechProviderSettings, SpeechSettingsChanged},
};
use gpui_kit::{
    AnyView, App, Context, Entity, EventEmitter, Window,
    base::Disableable,
    component::{
        ActiveTheme, IconName, Sizable, WindowExt,
        alert::Alert,
        button::{Button, ButtonVariant, ButtonVariants},
        collapsible::Collapsible,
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
            cx.subscribe(&downloads, move |panel, _, event: &FilesChanged, cx| {
                match event {
                    FilesChanged::Installed(Package::Runtime) => {
                        panel.setup = runtime::after_install()
                    }
                    FilesChanged::Cleared => {
                        panel.setup = engine_setup();
                        panel.expanded = panel.setup.status.requires_attention();
                    }
                    _ => {}
                }
                changed(cx)
            })
            .detach();
            let setup = engine_setup();
            let expanded = setup.status.requires_attention()
                || downloads
                    .read(cx)
                    .active
                    .as_ref()
                    .is_some_and(|t| t.request() == Package::Runtime);
            Panel {
                downloads,
                expanded,
                setup,
            }
        })
        .into()
    }

    fn open_session(&self, cx: &App) -> Result<SpeechSession, SpeechError> {
        let root = super::data_dir().ok_or(SpeechError::Configuration(
            "Cannot locate the Piper data folder.",
        ))?;
        if self
            .downloads
            .get()
            .is_some_and(|state| state.read(cx).clearing)
        {
            return Err(SpeechError::Configuration("Piper files are being deleted."));
        }
        if !super::installed(&root) {
            return Err(SpeechError::Configuration(
                "Install, update or repair Piper in Speech settings.",
            ));
        }
        Ok(SpeechSession::new(PiperBackend::new(root)?))
    }
}

enum FilesChanged {
    Installed(Package),
    Clearing,
    Cleared,
}
impl EventEmitter<FilesChanged> for Downloads {}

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
    fn request(&self) -> Package {
        self.pending_voice
            .map(Package::Voice)
            .unwrap_or(self.package)
    }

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
    clearing: bool,
    clear_error: Option<String>,
    error: Option<(Package, String)>,
}

impl Drop for Downloads {
    fn drop(&mut self) {
        if let Some(transfer) = &self.active {
            transfer.cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl Downloads {
    fn clear(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if self.clearing || self.active.is_some() {
            return;
        }
        self.clearing = true;
        self.error = None;
        self.clear_error = None;
        // Release the popup's speech session before removing its files.
        cx.emit(FilesChanged::Clearing);
        cx.notify();
        cx.spawn(async move |downloads, cx| {
            let result = cx
                .background_spawn(async move { std::fs::remove_dir_all(root) })
                .await;
            let _ = downloads.update(cx, |state, cx| {
                state.clearing = false;
                if let Err(error) = result
                    && error.kind() != std::io::ErrorKind::NotFound
                {
                    state.clear_error = Some(format!("Could not delete all Piper files. {error}"));
                }
                cx.emit(FilesChanged::Cleared);
                cx.notify();
            });
        })
        .detach();
    }

    fn start(&mut self, package: Package, cx: &mut Context<Self>) {
        if self.clearing || self.active.is_some() {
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
        self.clear_error = None;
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
                    cx.emit(FilesChanged::Installed(package));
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
            self.error = Some((transfer.request(), error));
            return None;
        }
        transfer.package = Package::Voice(transfer.pending_voice.take()?);
        transfer.bytes = 0;
        Some(transfer)
    }
}

fn engine_setup() -> EngineSetup {
    super::data_dir()
        .map(|root| runtime::setup(&root))
        .unwrap_or_else(EngineSetup::missing)
}

impl EngineStatus {
    fn label(self) -> &'static str {
        match self {
            Self::Missing => "Not installed",
            Self::Installed => "Installed",
            #[cfg(native_piper)]
            Self::UpdateAvailable => "Update available",
            #[cfg(native_piper)]
            Self::UpdateRequired => "Update required",
            #[cfg(native_piper)]
            Self::Damaged => "Repair required",
        }
    }

    fn requires_attention(self) -> bool {
        #[cfg(native_piper)]
        return matches!(self, Self::UpdateRequired | Self::Damaged);
        #[cfg(not(native_piper))]
        false
    }
}

struct Panel {
    downloads: Entity<Downloads>,
    setup: EngineSetup,
    expanded: bool,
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
            let current = active.filter(|t| t.request() == package);
            let title = if current.is_some() { "Cancel" } else { label };
            let button = Button::new(id)
                .small()
                .outline()
                .label(title)
                .accessibility_label(match package {
                    Package::Voice(voice) => format!("{title} {} voice", voice.language.name()),
                    Package::Runtime => title.to_owned(),
                })
                .disabled(downloads.clearing || (active.is_some() && current.is_none()))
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
                    let (size, label) = match transfer.package {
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

        let status = self.setup.status;
        let manual_install = active.is_some_and(|t| t.request() == Package::Runtime);
        let summary = if active.is_some_and(|t| t.package == Package::Runtime) {
            "Installing…"
        } else {
            status.label()
        };
        let color = match status {
            #[cfg(native_piper)]
            EngineStatus::Damaged | EngineStatus::UpdateRequired => cx.theme().warning,
            #[cfg(native_piper)]
            EngineStatus::UpdateAvailable => cx.theme().link,
            _ => muted,
        };
        let setup = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .when(!self.setup.detail.is_empty(), |row| {
                row.child(self.setup.detail.clone())
            })
            .when_some(self.setup.action, |row, label| {
                row.child(action(Package::Runtime, "piper-install".into(), label))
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
        #[cfg(not(native_piper))]
        let setup = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(runtime::INSTRUCTIONS)
            .child(setup);
        let expanded = self.expanded || manual_install;
        let runtime = Collapsible::new()
            .open(expanded)
            .child(
                Button::new("piper-runtime")
                    .ghost()
                    .w_full()
                    .small()
                    .icon(if expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .aria_expanded(expanded)
                    .accessibility_label(format!("Piper engine, {summary}"))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .justify_between()
                            .items_center()
                            .text_color(muted)
                            .child("Piper engine")
                            .child(div().text_color(color).child(summary)),
                    )
                    .disabled(manual_install)
                    .on_click(cx.listener(|panel, _, _, cx| {
                        panel.expanded = !panel.expanded;
                        cx.notify();
                    })),
            )
            .content(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .px(px(16.))
                    .py(px(8.))
                    .text_sm()
                    .text_color(muted)
                    .child(setup),
            );

        let rows = VOICES.into_iter().map(|voice| {
            let ready = voice.installed(&root);
            let status = if let Some(t) = active.filter(|t| t.request() == Package::Voice(voice)) {
                match t.package {
                    Package::Runtime => "Installing engine…",
                    Package::Voice(_) => "Downloading…",
                }
                .to_owned()
            } else if ready {
                "Downloaded".to_owned()
            } else {
                format!("{:.1} MB", voice.download_size() as f64 / 1_000_000.)
            };
            let card = Button::new(format!("piper-card-{}", voice.id))
                .link()
                .small()
                .label(voice.name)
                .tooltip(
                    if cfg!(native_piper) && voice.language == crate::Language::Japanese {
                        "View voice license. Includes the OpenJTalk dictionary."
                    } else {
                        "View voice license"
                    },
                )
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
        let help = if status == EngineStatus::Missing {
            "Download voices for offline speech. Your first download also installs Piper."
        } else {
            "Download voices for offline speech."
        };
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
            .when(
                status.requires_attention() && downloads.error.is_none() && !manual_install,
                |col| {
                    col.child(Alert::warning(
                        "piper-attention",
                        format!("{} for playback. See Piper engine below.", status.label()),
                    ))
                },
            )
            .when_some(downloads.error.clone(), |col, (request, error)| {
                let downloads = self.downloads.clone();
                col.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().flex_1().child(Alert::warning("piper-error", error)))
                        .child(
                            Button::new("piper-retry")
                                .small()
                                .outline()
                                .label("Retry")
                                .on_click(move |_, _, cx| {
                                    downloads.update(cx, |state, cx| state.start(request, cx))
                                }),
                        ),
                )
            })
            .child(voices)
            .child(runtime)
            .when_some(downloads.clear_error.clone(), |col, error| {
                col.child(Alert::error("piper-clear-error", error))
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .child(clear_button(self.downloads.clone(), root, cx)),
            )
            .into_any_element()
    }
}

fn clear_button(downloads: Entity<Downloads>, root: PathBuf, cx: &App) -> Button {
    let state = downloads.read(cx);
    Button::new("piper-clear")
        .small()
        .outline()
        .label(if state.clearing { "Deleting…" } else { "Delete all Piper files…" })
        .disabled(state.clearing || state.active.is_some() || !root.try_exists().unwrap_or(true))
        .on_click(move |_, window, cx| {
            let downloads = downloads.clone();
            let root = root.clone();
            window.open_alert_dialog(cx, move |dialog, _, _| {
                let downloads = downloads.clone();
                let root = root.clone();
                dialog
                    .confirm()
                    .title("Delete all Piper files?")
                    .description("This stops playback and permanently deletes everything in the Piper data folder, including the engine, voices and dictionaries. Download a voice to use Piper again.")
                    .cancel_text("Cancel")
                    .ok_text("Delete all files")
                    .ok_variant(ButtonVariant::Danger)
                    .on_ok(move |_, _, cx| {
                        downloads.update(cx, |state, cx| state.clear(root.clone(), cx));
                        true
                    })
            });
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    use gpui::test::TestWindowExt;
    use gpui_kit as gpui;

    struct ClearPanel(Entity<Downloads>, PathBuf);

    impl Render for ClearPanel {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            clear_button(self.0.clone(), self.1.clone(), cx)
        }
    }

    #[gpui::test]
    fn piper_clear_requires_confirmation_and_preserves_siblings(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("piper");
        let sibling = dir.path().join("settings.json");
        std::fs::write(&sibling, "keep").unwrap();
        for name in [
            "native/piper-worker",
            "runtime/ready",
            "openjtalk/sys.dic",
            "voice.onnx",
            "worker.zip",
        ] {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "test").unwrap();
        }
        cx.update(|cx| {
            gpui::init(cx);
            cx.set_reduce_motion(true);
        });
        let (_, cx) = cx.add_window_view(|window, cx| {
            let downloads = cx.new(|_| Downloads::default());
            let view = cx.new(|_| ClearPanel(downloads, root.clone()));
            gpui::component::Root::new(view, window, cx)
        });
        for answer in ["cancel", "ok"] {
            cx.update(|window, cx| window.click("piper-clear", cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.render_frame(cx);
                assert!(window.has_active_dialog(cx));
                assert!(root.join("voice.onnx").exists());
                window.click(answer, cx);
            });
            cx.run_until_parked();
            assert_eq!(root.exists(), answer == "cancel");
            assert_eq!(std::fs::read_to_string(&sibling).unwrap(), "keep");
        }
    }

    fn start(request: Package, runtime_missing: bool) -> Downloads {
        Downloads {
            active: Some(Transfer::new(request, runtime_missing)),
            error: None,
            clearing: false,
            clear_error: None,
        }
    }

    #[test]
    fn first_download_installs_piper_then_only_the_requested_voice() {
        let request = Package::Voice(VOICES[2]);
        let mut downloads = start(request, true);
        let first = downloads.active.as_mut().unwrap();
        assert_eq!(first.package, Package::Runtime);
        assert_eq!(first.request(), request);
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
        assert_eq!(failed.error, Some((request, "Install failed".into())));

        let mut cancelled = start(request, true);
        let first = cancelled.active.as_ref().unwrap();
        first.cancel.store(true, Ordering::Relaxed);
        assert!(cancelled.finish(Ok(())).is_none());
        assert!(cancelled.error.is_none());
    }
}
