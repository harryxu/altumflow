use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use gpui::{
    App, Context, Entity, EventEmitter,
    component::{
        ActiveTheme, Sizable,
        alert::Alert,
        button::{Button, ButtonVariants},
        group_box::{GroupBox, GroupBoxVariants},
        spinner::Spinner,
    },
    div,
    prelude::*,
    px,
};

use crate::translation::{
    Provider, TranslationBackend, UnconfiguredBackend,
    ecdict::{self, DownloadStage, EcdictBackend},
};

use super::{ProviderChanged, matches_query, preferences::ConfigFile};

const ECDICT_KEYWORDS: &[&str] = &[
    "ECDICT",
    "Translation Providers",
    "English to Chinese",
    "Offline Dictionary",
    "Download Database",
    "ecdict",
    "stardict.db",
];

enum DownloadState {
    Idle,
    Downloading {
        stage: DownloadStage,
        cancel: Arc<AtomicBool>,
    },
}

pub(super) struct EcdictSettings {
    enabled: bool,
    db_path: Option<PathBuf>,
    download_state: DownloadState,
    action_error: Option<String>,
    preferences: ConfigFile,
    save_failed: bool,
}

impl EventEmitter<ProviderChanged> for EcdictSettings {}

impl EcdictSettings {
    pub(super) fn load(preferences: ConfigFile) -> Self {
        Self::with_db_path(preferences, ecdict::default_database_path())
    }

    pub(super) fn with_db_path(preferences: ConfigFile, db_path: Option<PathBuf>) -> Self {
        let enabled = preferences.load()["translators"]["ecdict"]["enabled"]
            .as_bool()
            .unwrap_or(false);
        Self {
            enabled,
            db_path,
            download_state: DownloadState::Idle,
            action_error: None,
            preferences,
            save_failed: false,
        }
    }

    pub(super) fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub(super) fn backend(&self) -> Option<Arc<dyn TranslationBackend>> {
        if !self.enabled {
            return None;
        }
        match &self.db_path {
            Some(path) => Some(Arc::new(EcdictBackend::new(path.clone()))),
            None => Some(Arc::new(UnconfiguredBackend(
                "Download the ECDICT database in Settings.",
            ))),
        }
    }

    pub(super) fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.enabled = enabled;
        self.save_failed = self
            .preferences
            .save_section(
                &["translators", "ecdict"],
                serde_json::json!({"enabled": self.enabled}),
            )
            .is_err();
        cx.emit(ProviderChanged(Provider::Ecdict));
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn set_db_path_for_test(
        &mut self,
        db_path: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.db_path = db_path;
        cx.notify();
    }

    fn start_download(&mut self, cx: &mut Context<Self>) {
        if matches!(self.download_state, DownloadState::Downloading { .. }) {
            return;
        }
        let Some(target_path) = self.db_path.clone() else {
            self.action_error = Some("Could not determine local data directory.".to_owned());
            cx.notify();
            return;
        };

        let cancel = Arc::new(AtomicBool::new(false));
        self.download_state = DownloadState::Downloading {
            stage: DownloadStage::Downloading { bytes: 0 },
            cancel: cancel.clone(),
        };
        self.action_error = None;
        cx.notify();

        let (progress_tx, progress_rx) = async_channel::unbounded();
        let worker = cx.background_spawn(async move {
            ecdict::download_database(&target_path, &cancel, |stage| {
                let _ = progress_tx.try_send(stage);
            })
        });

        cx.spawn(async move |settings, cx| {
            let progress_task = cx.spawn({
                let settings = settings.clone();
                async move |cx| {
                    while let Ok(stage) = progress_rx.recv().await {
                        let _ = settings.update(cx, |settings, cx| {
                            if let DownloadState::Downloading { stage: current, .. } =
                                &mut settings.download_state
                            {
                                *current = stage;
                                cx.notify();
                            }
                        });
                    }
                }
            });

            let result = worker.await;
            drop(progress_task);

            let _ = settings.update(cx, |settings, cx| {
                settings.download_state = DownloadState::Idle;
                settings.action_error = result.err();
                cx.notify();
            });
        })
        .detach();
    }

    fn cancel_download(&mut self, cx: &mut Context<Self>) {
        if let DownloadState::Downloading { cancel, .. } = &self.download_state {
            cancel.store(true, Ordering::Relaxed);
            cx.notify();
        }
    }

    fn delete_database(&mut self, cx: &mut Context<Self>) {
        let Some(path) = &self.db_path else {
            return;
        };
        match ecdict::delete_database(path) {
            Ok(()) => {
                self.action_error = None;
            }
            Err(error) => {
                self.action_error = Some(format!("Could not delete local database: {error}"));
            }
        }
        cx.notify();
    }

    pub(super) fn has_match(query: &str) -> bool {
        matches_query(query, ECDICT_KEYWORDS)
    }

    pub(super) fn render_panel(
        entity: &Entity<Self>,
        query: &str,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let show_panel = Self::has_match(query);
        let state = entity.read(cx);
        let save_failed = state.save_failed;
        let action_error = state.action_error.clone();
        let db_path = state.db_path.clone();
        let db_size = db_path
            .as_deref()
            .and_then(|path| fs::metadata(path).ok())
            .filter(|meta| meta.is_file())
            .map(|meta| meta.len());
        let downloading_stage = match &state.download_state {
            DownloadState::Idle => None,
            DownloadState::Downloading { stage, .. } => Some(*stage),
        };

        div()
            .id("ecdict-settings")
            .flex()
            .flex_col()
            .gap(px(20.))
            .when(show_panel, |panel| {
                let entity_for_download = entity.clone();
                let entity_for_redownload = entity.clone();
                let entity_for_cancel = entity.clone();
                let entity_for_delete = entity.clone();

                let scope_box = GroupBox::new()
                    .id("ecdict-scope")
                    .outline()
                    .title("Dictionary Scope")
                    .child(Alert::info(
                        "ecdict-language-note",
                        "Offline English-to-Chinese dictionary powered by ECDICT. Only English to Chinese translation is supported.",
                    ));

                let mut database_box = GroupBox::new()
                    .id("ecdict-database")
                    .outline()
                    .title("Local Database")
                    .when_some(db_path.as_ref(), |group, path| {
                        group.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(format!("Path: {}", path.display())),
                        )
                    });

                database_box = if let Some(stage) = downloading_stage {
                    let status_text = match stage {
                        DownloadStage::Downloading { bytes } => {
                            format!("Downloading ecdict-sqlite-28.zip… ({})", format_bytes(bytes))
                        }
                        DownloadStage::Extracting => "Extracting stardict.db…".to_owned(),
                    };
                    database_box
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .text_color(muted)
                                .child(Spinner::new().xsmall())
                                .child(status_text),
                        )
                        .child(
                            div().flex().gap(px(8.)).child(
                                Button::new("ecdict-cancel")
                                    .small()
                                    .outline()
                                    .label("Cancel")
                                    .on_click(move |_, _, cx| {
                                        entity_for_cancel.update(cx, |settings, cx| {
                                            settings.cancel_download(cx);
                                        });
                                    }),
                            ),
                        )
                } else if let Some(bytes) = db_size {
                    database_box
                        .child(
                            div()
                                .text_color(muted)
                                .child(format!("Database ready ({}).", format_bytes(bytes))),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .child(
                                    Button::new("ecdict-redownload")
                                        .small()
                                        .outline()
                                        .label("Re-download")
                                        .on_click(move |_, _, cx| {
                                            entity_for_redownload.update(cx, |settings, cx| {
                                                settings.start_download(cx);
                                            });
                                        }),
                                )
                                .child(
                                    Button::new("ecdict-delete")
                                        .small()
                                        .danger()
                                        .label("Delete")
                                        .on_click(move |_, _, cx| {
                                            entity_for_delete.update(cx, |settings, cx| {
                                                settings.delete_database(cx);
                                            });
                                        }),
                                ),
                        )
                } else {
                    database_box
                        .child(div().text_color(muted).child(
                            "Local database not downloaded. Download ecdict-sqlite-28.zip to enable offline lookups.",
                        ))
                        .child(
                            div().flex().gap(px(8.)).child(
                                Button::new("ecdict-download")
                                    .small()
                                    .primary()
                                    .label("Download Database")
                                    .on_click(move |_, _, cx| {
                                        entity_for_download.update(cx, |settings, cx| {
                                            settings.start_download(cx);
                                        });
                                    }),
                            ),
                        )
                };

                if let Some(error) = action_error {
                    database_box = database_box.child(Alert::error("ecdict-action-error", error));
                }
                if save_failed {
                    database_box = database_box.child(Alert::warning(
                        "ecdict-save",
                        "Could not save the ECDICT preference.",
                    ));
                }

                panel.child(scope_box).child(database_box)
            })
    }
}

fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= MB {
        format!("{:.1} MB", bytes as f64 / MB)
    } else if bytes as f64 >= KB {
        format!("{:.1} KB", bytes as f64 / KB)
    } else {
        format!("{bytes} B")
    }
}
