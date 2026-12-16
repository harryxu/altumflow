use std::{
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, Window,
    base::Disableable,
    component::{
        ActiveTheme, IndexPath, Sizable,
        alert::Alert,
        button::{Button, ButtonVariants},
        group_box::{GroupBox, GroupBoxVariants},
        searchable_list::SearchableVec,
        select::{Select, SelectEvent, SelectState},
        spinner::Spinner,
    },
    div,
    prelude::*,
    px,
};

use super::{
    Catalog, CatalogEntry, DownloadStage, FREEDICT_PROVIDER, FreeDictBackend, LanguagePair,
    NO_DATABASES_ERROR,
};
use crate::settings::{
    AppSettings, ProviderChanged, ProviderPanel, ProviderSettings, SettingsWindow, matches_query,
    preferences::{ConfigFile, ProviderToggle},
};
use crate::{
    translation::{Language, TranslationBackend, TranslationProvider, UnconfiguredBackend},
    ui::SelectOption,
};

const FREEDICT_KEYWORDS: &[&str] = &[
    "FreeDict",
    "freedict",
    "Translation Providers",
    "Offline Dictionary",
    "Download Dictionary",
    "Download Database",
    "Local Database",
    "English",
    "Chinese",
    "Japanese",
    "Korean",
    "French",
    "German",
];

type LanguageSelect = SelectState<SearchableVec<SelectOption<Language>>>;

enum CatalogState {
    Idle,
    Loading,
    Error(String),
}

enum DownloadState {
    Idle,
    Downloading {
        pair: LanguagePair,
        stage: DownloadStage,
        cancel: Arc<AtomicBool>,
    },
}

pub(crate) fn provider_settings(
    preferences: ConfigFile,
    cx: &mut Context<AppSettings>,
) -> Rc<dyn ProviderSettings> {
    let entity = cx.new(|_| FreeDictSettings::load(preferences));
    Rc::new(FreeDictProviderSettings(entity))
}

#[cfg(test)]
fn provider_settings_with_data_dir(
    preferences: ConfigFile,
    data_dir: Option<PathBuf>,
    catalog: Option<Catalog>,
    cx: &mut Context<AppSettings>,
) -> Rc<dyn ProviderSettings> {
    let entity =
        cx.new(|_| FreeDictSettings::with_data_dir_and_catalog(preferences, data_dir, catalog));
    Rc::new(FreeDictProviderSettings(entity))
}

struct FreeDictProviderSettings(Entity<FreeDictSettings>);

impl ProviderSettings for FreeDictProviderSettings {
    fn provider(&self) -> &dyn TranslationProvider {
        &FREEDICT_PROVIDER
    }

    fn is_enabled(&self, cx: &App) -> bool {
        self.0.read(cx).is_enabled()
    }

    fn set_enabled(&self, enabled: bool, cx: &mut App) {
        self.0
            .update(cx, |settings, cx| settings.set_enabled(enabled, cx));
    }

    fn backend(&self, cx: &App) -> Option<Arc<dyn TranslationBackend>> {
        self.0.read(cx).backend()
    }

    fn subscribe_changes(&self, cx: &mut Context<AppSettings>) {
        cx.subscribe(&self.0, |_, _, event: &ProviderChanged, cx| {
            cx.emit(*event);
        })
        .detach();
    }

    fn open_panel(
        &self,
        window: &mut Window,
        cx: &mut Context<SettingsWindow>,
    ) -> Box<dyn ProviderPanel> {
        cx.observe(&self.0, |_, _, cx| cx.notify()).detach();
        let (initial_source, initial_target) = {
            let settings = self.0.read(cx);
            (settings.selected_source, settings.selected_target)
        };
        let source_select = language_select(initial_source, self.0.clone(), true, window, cx);
        let target_select = language_select(initial_target, self.0.clone(), false, window, cx);
        self.0
            .update(cx, |settings, cx| settings.ensure_catalog_loaded(cx));
        Box::new(FreeDictPanel {
            settings: self.0.clone(),
            source_select,
            target_select,
        })
    }
}

fn language_select(
    selected: Language,
    settings: Entity<FreeDictSettings>,
    is_source: bool,
    window: &mut Window,
    cx: &mut Context<SettingsWindow>,
) -> Entity<LanguageSelect> {
    let options: Vec<SelectOption<Language>> = Language::ALL
        .into_iter()
        .map(|language| SelectOption {
            label: language.name(),
            value: language,
        })
        .collect();
    let selected_ix = options
        .iter()
        .position(|option| option.value == selected)
        .map(IndexPath::new);
    let select = cx.new(|cx| {
        SelectState::new(SearchableVec::new(options), selected_ix, window, cx).searchable(true)
    });
    cx.subscribe_in(&select, window, move |_, _, event, _, cx| {
        if let SelectEvent::Confirm(Some(language)) = event {
            let language = *language;
            settings.update(cx, |settings, cx| {
                if is_source {
                    settings.set_selected_source(language, cx);
                } else {
                    settings.set_selected_target(language, cx);
                }
            });
        }
    })
    .detach();
    select
}

struct FreeDictPanel {
    settings: Entity<FreeDictSettings>,
    source_select: Entity<LanguageSelect>,
    target_select: Entity<LanguageSelect>,
}

impl ProviderPanel for FreeDictPanel {
    fn has_match(&self, query: &str, _: &App) -> bool {
        FreeDictSettings::has_match(query)
    }

    fn render(&self, query: &str, cx: &App) -> AnyElement {
        FreeDictSettings::render_panel(
            &self.settings,
            &self.source_select,
            &self.target_select,
            query,
            cx,
        )
        .into_any_element()
    }
}

struct FreeDictSettings {
    toggle: ProviderToggle,
    data_dir: Option<PathBuf>,
    selected_source: Language,
    selected_target: Language,
    catalog: Option<Catalog>,
    catalog_state: CatalogState,
    auto_fetch_catalog: bool,
    download_state: DownloadState,
    action_error: Option<String>,
}

impl EventEmitter<ProviderChanged> for FreeDictSettings {}

impl FreeDictSettings {
    fn load(preferences: ConfigFile) -> Self {
        let data_dir = super::default_data_dir();
        let catalog = data_dir.as_deref().and_then(super::load_cached_catalog);
        Self {
            toggle: ProviderToggle::load(&FREEDICT_PROVIDER, preferences),
            data_dir,
            selected_source: Language::English,
            selected_target: Language::Chinese,
            catalog,
            catalog_state: CatalogState::Idle,
            // Headless settings tests use catalog fixtures and need no network access.
            auto_fetch_catalog: !cfg!(test),
            download_state: DownloadState::Idle,
            action_error: None,
        }
    }

    #[cfg(test)]
    fn with_data_dir_and_catalog(
        preferences: ConfigFile,
        data_dir: Option<PathBuf>,
        catalog: Option<Catalog>,
    ) -> Self {
        let catalog = catalog.or_else(|| data_dir.as_deref().and_then(super::load_cached_catalog));
        Self {
            toggle: ProviderToggle::load(&FREEDICT_PROVIDER, preferences),
            data_dir,
            selected_source: Language::English,
            selected_target: Language::Chinese,
            catalog,
            catalog_state: CatalogState::Idle,
            auto_fetch_catalog: false,
            download_state: DownloadState::Idle,
            action_error: None,
        }
    }

    fn is_enabled(&self) -> bool {
        self.toggle.is_enabled()
    }

    fn backend(&self) -> Option<Arc<dyn TranslationBackend>> {
        if !self.toggle.is_enabled() {
            return None;
        }
        match &self.data_dir {
            Some(dir) => Some(Arc::new(FreeDictBackend::new(dir.clone()))),
            None => Some(Arc::new(UnconfiguredBackend(NO_DATABASES_ERROR))),
        }
    }

    fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.toggle.set_enabled(enabled);
        cx.emit(ProviderChanged(FREEDICT_PROVIDER.id()));
        cx.notify();
    }

    fn set_selected_source(&mut self, language: Language, cx: &mut Context<Self>) {
        if self.selected_source != language {
            self.selected_source = language;
            self.action_error = None;
            cx.notify();
        }
    }

    fn set_selected_target(&mut self, language: Language, cx: &mut Context<Self>) {
        if self.selected_target != language {
            self.selected_target = language;
            self.action_error = None;
            cx.notify();
        }
    }

    fn ensure_catalog_loaded(&mut self, cx: &mut Context<Self>) {
        if !self.auto_fetch_catalog {
            return;
        }
        if matches!(self.catalog_state, CatalogState::Loading) {
            return;
        }
        self.refresh_catalog(cx);
    }

    fn refresh_catalog(&mut self, cx: &mut Context<Self>) {
        if matches!(self.catalog_state, CatalogState::Loading) {
            return;
        }
        let Some(data_dir) = self.data_dir.clone() else {
            self.catalog_state =
                CatalogState::Error("Could not determine local data directory.".to_owned());
            cx.notify();
            return;
        };

        self.catalog_state = CatalogState::Loading;
        cx.notify();

        let worker = cx.background_spawn(async move { super::fetch_catalog(&data_dir) });
        cx.spawn(async move |settings, cx| {
            let result = worker.await;
            let _ = settings.update(cx, |settings, cx| {
                match result {
                    Ok(catalog) => {
                        settings.catalog = Some(catalog);
                        settings.catalog_state = CatalogState::Idle;
                    }
                    Err(error) => {
                        settings.catalog_state = CatalogState::Error(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_download(&mut self, entry: CatalogEntry, cx: &mut Context<Self>) {
        if matches!(self.download_state, DownloadState::Downloading { .. }) {
            return;
        }
        let Some(data_dir) = self.data_dir.clone() else {
            self.action_error = Some("Could not determine local data directory.".to_owned());
            cx.notify();
            return;
        };

        let cancel = Arc::new(AtomicBool::new(false));
        let pair = entry.pair;
        let total_bytes = entry.size_bytes;
        self.download_state = DownloadState::Downloading {
            pair,
            stage: DownloadStage::Downloading {
                bytes: 0,
                total_bytes,
            },
            cancel: cancel.clone(),
        };
        self.action_error = None;
        cx.notify();

        let (progress_tx, progress_rx) = async_channel::unbounded();
        let worker = cx.background_spawn(async move {
            super::download_dictionary(&data_dir, &entry, &cancel, |stage| {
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
                match result {
                    Ok(()) => {
                        settings.action_error = None;
                        cx.emit(ProviderChanged(FREEDICT_PROVIDER.id()));
                    }
                    Err(error) => {
                        settings.action_error = Some(error);
                    }
                }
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

    fn delete_dictionary(&mut self, pair: LanguagePair, cx: &mut Context<Self>) {
        let Some(data_dir) = &self.data_dir else {
            return;
        };
        match super::delete_dictionary(data_dir, pair) {
            Ok(()) => {
                self.action_error = None;
                cx.emit(ProviderChanged(FREEDICT_PROVIDER.id()));
            }
            Err(error) => {
                self.action_error = Some(format!("Could not delete local dictionary: {error}"));
            }
        }
        cx.notify();
    }

    fn has_match(query: &str) -> bool {
        matches_query(query, FREEDICT_KEYWORDS)
    }

    fn render_panel(
        entity: &Entity<Self>,
        source_select: &Entity<LanguageSelect>,
        target_select: &Entity<LanguageSelect>,
        query: &str,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let show_panel = Self::has_match(query);
        let state = entity.read(cx);
        let save_failed = state.toggle.save_failed();
        let action_error = state.action_error.clone();
        let data_dir = state.data_dir.clone();
        let selected_source = state.selected_source;
        let selected_target = state.selected_target;
        let selected_pair = LanguagePair::new(selected_source, selected_target);
        let catalog = state.catalog.clone();
        let catalog_loading = matches!(state.catalog_state, CatalogState::Loading);
        let catalog_error = match &state.catalog_state {
            CatalogState::Error(error) => Some(error.clone()),
            _ => None,
        };
        let active_download = match &state.download_state {
            DownloadState::Idle => None,
            DownloadState::Downloading { pair, stage, .. } => Some((*pair, *stage)),
        };
        let installed_list = data_dir
            .as_deref()
            .map(super::list_installed_dictionaries)
            .unwrap_or_default();
        let selected_installed = installed_list
            .iter()
            .find(|dict| dict.pair == selected_pair)
            .cloned();
        let selected_catalog_entry = catalog
            .as_ref()
            .and_then(|catalog| catalog.get(selected_pair).cloned());

        div()
            .id("freedict-settings")
            .flex()
            .flex_col()
            .gap(px(20.))
            .when(show_panel, |panel| {
                let entity_for_refresh = entity.clone();
                let entity_for_retry = entity.clone();
                let entity_for_cancel = entity.clone();
                let entity_for_active_cancel = entity.clone();
                let entity_for_download = entity.clone();
                let entity_for_redownload = entity.clone();
                let entity_for_delete_selected = entity.clone();

                let mut selector_box = GroupBox::new()
                    .id("freedict-pair-selector")
                    .outline()
                    .title("Dictionary Selection")
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div().w(px(140.)).child(
                                            Select::new(source_select)
                                                .small()
                                                .placeholder("Source"),
                                        ),
                                    )
                                    .child(div().text_color(muted).child("→"))
                                    .child(
                                        div().w(px(140.)).child(
                                            Select::new(target_select)
                                                .small()
                                                .placeholder("Target"),
                                        ),
                                    ),
                            )
                            .child(
                                Button::new("freedict-refresh-catalog")
                                    .small()
                                    .outline()
                                    .label(if catalog_loading {
                                        "Refreshing…"
                                    } else {
                                        "Refresh"
                                    })
                                    .disabled(catalog_loading)
                                    .on_click(move |_, _, cx| {
                                        entity_for_refresh.update(cx, |settings, cx| {
                                            settings.refresh_catalog(cx);
                                        });
                                    }),
                            ),
                    );

                let another_download_active = active_download
                    .is_some_and(|(downloading_pair, _)| downloading_pair != selected_pair);

                if selected_source == selected_target {
                    selector_box = selector_box.child(Alert::warning(
                        "freedict-same-language",
                        "Select different source and target languages.",
                    ));
                } else if let Some((pair, stage)) =
                    active_download.filter(|(pair, _)| *pair == selected_pair)
                {
                    selector_box = selector_box
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .text_color(muted)
                                .child(Spinner::new().xsmall())
                                .child(format_download_stage(pair, stage)),
                        )
                        .child(
                            div().flex().gap(px(8.)).child(
                                Button::new("freedict-cancel")
                                    .small()
                                    .outline()
                                    .label("Cancel")
                                    .on_click(move |_, _, cx| {
                                        entity_for_cancel.update(cx, |settings, cx| {
                                            settings.cancel_download(cx);
                                        });
                                    }),
                            ),
                        );
                } else if let Some(installed) = selected_installed {
                    let update_available = selected_catalog_entry.as_ref().is_some_and(|entry| {
                        has_newer_version(installed.version.as_deref(), &entry.version)
                    });
                    let mut status = format!(
                        "{} dictionary ready ({})",
                        selected_pair.display_name(),
                        format_bytes(installed.size_bytes)
                    );
                    if let Some(version) = &installed.version {
                        status.push_str(&format!(", v{version}"));
                    }
                    status.push('.');
                    if let Some(entry) = selected_catalog_entry.as_ref().filter(|_| update_available)
                    {
                        status.push_str(&format!(" Update available (v{}).", entry.version));
                    }

                    let mut actions = div().flex().gap(px(8.));
                    if let Some(entry) = selected_catalog_entry {
                        let button_label = if update_available {
                            "Update"
                        } else {
                            "Re-download"
                        };
                        let mut button = Button::new("freedict-redownload")
                            .small()
                            .label(button_label)
                            .disabled(another_download_active)
                            .on_click(move |_, _, cx| {
                                let entry = entry.clone();
                                entity_for_redownload.update(cx, |settings, cx| {
                                    settings.start_download(entry, cx);
                                });
                            });
                        button = if update_available {
                            button.primary()
                        } else {
                            button.outline()
                        };
                        actions = actions.child(button);
                    }
                    actions = actions.child(
                        Button::new("freedict-delete-selected")
                            .small()
                            .danger()
                            .label("Delete")
                            .on_click(move |_, _, cx| {
                                entity_for_delete_selected.update(cx, |settings, cx| {
                                    settings.delete_dictionary(selected_pair, cx);
                                });
                            }),
                    );
                    selector_box = selector_box
                        .child(div().text_color(muted).child(status))
                        .child(actions);
                } else if let Some(entry) = selected_catalog_entry {
                    let mut details = Vec::new();
                    if let Some(headwords) = entry.headwords {
                        details.push(format!("{headwords} headwords"));
                    }
                    if let Some(size) = entry.size_bytes {
                        details.push(format_bytes(size));
                    }
                    if !entry.version.is_empty() {
                        details.push(format!("v{}", entry.version));
                    }
                    let summary = if details.is_empty() {
                        format!(
                            "Dictionary for {} is not downloaded yet.",
                            selected_pair.display_name()
                        )
                    } else {
                        format!(
                            "Dictionary for {} is not downloaded yet ({}).",
                            selected_pair.display_name(),
                            details.join(", ")
                        )
                    };
                    selector_box = selector_box
                        .child(div().text_color(muted).child(summary))
                        .child(
                            div().flex().gap(px(8.)).child(
                                Button::new("freedict-download")
                                    .small()
                                    .primary()
                                    .label("Download Dictionary")
                                    .disabled(another_download_active)
                                    .on_click(move |_, _, cx| {
                                        let entry = entry.clone();
                                        entity_for_download.update(cx, |settings, cx| {
                                            settings.start_download(entry, cx);
                                        });
                                    }),
                            ),
                        );
                } else if catalog_loading {
                    selector_box = selector_box.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_color(muted)
                            .child(Spinner::new().xsmall())
                            .child("Loading FreeDict catalog…"),
                    );
                } else if catalog.is_some() {
                    selector_box = selector_box.child(Alert::info(
                        "freedict-unsupported-pair",
                        format!(
                            "FreeDict does not provide a dictionary for {}.",
                            selected_pair.display_name()
                        ),
                    ));
                } else {
                    selector_box = selector_box
                        .child(div().text_color(muted).child(
                            "FreeDict catalog is not loaded yet. Refresh to check available dictionaries.",
                        ))
                        .child(
                            div().flex().gap(px(8.)).child(
                                Button::new("freedict-retry-catalog")
                                    .small()
                                    .outline()
                                    .label("Refresh Catalog")
                                    .on_click(move |_, _, cx| {
                                        entity_for_retry.update(cx, |settings, cx| {
                                            settings.refresh_catalog(cx);
                                        });
                                    }),
                            ),
                        );
                }

                if let Some((downloading_pair, stage)) =
                    active_download.filter(|(pair, _)| *pair != selected_pair)
                {
                    selector_box = selector_box.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .pt(px(4.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .text_xs()
                                    .text_color(muted)
                                    .child(Spinner::new().xsmall())
                                    .child(format_download_stage(downloading_pair, stage)),
                            )
                            .child(
                                Button::new("freedict-cancel-active")
                                    .xsmall()
                                    .outline()
                                    .label("Cancel")
                                    .on_click(move |_, _, cx| {
                                        entity_for_active_cancel.update(cx, |settings, cx| {
                                            settings.cancel_download(cx);
                                        });
                                    }),
                            ),
                    );
                }

                if let Some(error) = catalog_error {
                    selector_box =
                        selector_box.child(Alert::error("freedict-catalog-error", error));
                }
                if let Some(error) = action_error {
                    selector_box = selector_box.child(Alert::error("freedict-action-error", error));
                }
                if save_failed {
                    selector_box = selector_box.child(Alert::warning(
                        "freedict-save",
                        "Could not save the FreeDict preference.",
                    ));
                }

                let mut installed_box = GroupBox::new()
                    .id("freedict-installed")
                    .outline()
                    .title("Downloaded Dictionaries")
                    .when_some(data_dir.as_ref(), |group, dir| {
                        group.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(format!("Directory: {}", dir.display())),
                        )
                    });

                if installed_list.is_empty() {
                    installed_box = installed_box.child(
                        div()
                            .text_color(muted)
                            .child("No FreeDict dictionaries downloaded yet."),
                    );
                } else {
                    for dict in installed_list {
                        let pair = dict.pair;
                        let stem = pair.file_stem();
                        let catalog_entry = catalog.as_ref().and_then(|c| c.get(pair).cloned());
                        let update_available = catalog_entry.as_ref().is_some_and(|entry| {
                            has_newer_version(dict.version.as_deref(), &entry.version)
                        });
                        let mut subtitle = format_bytes(dict.size_bytes);
                        if let Some(version) = &dict.version {
                            subtitle.push_str(&format!(" · v{version}"));
                        }
                        if let Some(headwords) = dict.headwords {
                            subtitle.push_str(&format!(" · {headwords} entries"));
                        }

                        let entity_for_item_download = entity.clone();
                        let entity_for_item_delete = entity.clone();
                        let any_downloading = active_download.is_some();

                        let mut row_actions = div().flex().items_center().gap(px(6.));
                        if let Some(entry) = catalog_entry {
                            let label = if update_available {
                                "Update"
                            } else {
                                "Re-download"
                            };
                            let mut btn = Button::new(format!("freedict-redownload-{stem}"))
                                .xsmall()
                                .label(label)
                                .disabled(any_downloading)
                                .on_click(move |_, _, cx| {
                                    let entry = entry.clone();
                                    entity_for_item_download.update(cx, |settings, cx| {
                                        settings.start_download(entry, cx);
                                    });
                                });
                            btn = if update_available {
                                btn.primary()
                            } else {
                                btn.outline()
                            };
                            row_actions = row_actions.child(btn);
                        }
                        row_actions = row_actions.child(
                            Button::new(format!("freedict-delete-{stem}"))
                                .xsmall()
                                .danger()
                                .label("Delete")
                                .on_click(move |_, _, cx| {
                                    entity_for_item_delete.update(cx, |settings, cx| {
                                        settings.delete_dictionary(pair, cx);
                                    });
                                }),
                        );

                        installed_box = installed_box.child(
                            div()
                                .id(format!("freedict-installed-{stem}"))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(12.))
                                .pt(px(8.))
                                .border_t_1()
                                .border_color(border)
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .child(pair.display_name())
                                        .child(div().text_xs().text_color(muted).child(subtitle)),
                                )
                                .child(row_actions),
                        );
                    }
                }

                panel.child(selector_box).child(installed_box)
            })
    }
}

fn has_newer_version(installed: Option<&str>, catalog_version: &str) -> bool {
    let catalog_version = catalog_version.trim();
    if catalog_version.is_empty() {
        return false;
    }
    match installed.map(str::trim).filter(|v| !v.is_empty()) {
        Some(local) => local != catalog_version,
        None => false,
    }
}

fn format_download_stage(pair: LanguagePair, stage: DownloadStage) -> String {
    let name = pair.display_name();
    match stage {
        DownloadStage::Downloading { bytes, total_bytes } => match total_bytes {
            Some(total) if total > 0 => format!(
                "Downloading {name}… ({} / {})",
                format_bytes(bytes),
                format_bytes(total)
            ),
            _ => format!("Downloading {name}… ({})", format_bytes(bytes)),
        },
        DownloadStage::Extracting => format!("Extracting {name}…"),
        DownloadStage::Importing => format!("Importing {name} into SQLite…"),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::tests::{open_settings_with, type_search};
    use gpui::{TestAppContext, test::TestWindowExt};

    #[gpui::test]
    async fn freedict_panel_checks_selected_pair_and_manages_installed_dictionaries(
        cx: &mut TestAppContext,
    ) {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("altumflow-settings-freedict-{unique}"));
        std::fs::create_dir_all(&dir).unwrap();

        let catalog = super::super::parse_catalog_json(
        br#"[
            {
                "name": "eng-zho",
                "headwords": 15000,
                "releases": [
                    {"platform": "dictd", "version": "0.2", "size": 1048576, "URL": "https://example.test/eng-zho.tar.xz"}
                ]
            },
            {
                "name": "eng-deu",
                "headwords": 140000,
                "releases": [
                    {"platform": "dictd", "version": "1.9", "size": 5242880, "URL": "https://example.test/eng-deu.tar.xz"}
                ]
            }
        ]"#,
    )
    .unwrap();

        let (handle, view, _) = open_settings_with(
            |cx| {
                let config = ConfigFile::default();
                let providers = vec![provider_settings_with_data_dir(
                    config.clone(),
                    Some(dir.clone()),
                    Some(catalog),
                    cx,
                )];
                AppSettings::with_providers(config, providers, cx)
            },
            cx,
        )
        .await;

        type_search(handle, &view, "freedict", cx);
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("provider-enabled-freedict").is_some());
            // Default selection (English -> Chinese) is in catalog but not downloaded yet.
            assert!(window.try_find("freedict-download").is_some());
            assert!(window.try_find("freedict-delete-selected").is_none());
            assert!(window.try_find("freedict-installed-eng-zho").is_none());
        })
        .unwrap();

        // Simulate downloaded English -> Chinese database.
        let db_path = dir.join("eng-zho.db");
        std::fs::write(&db_path, b"fixture-db").unwrap();
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("freedict-download").is_none());
            assert!(window.try_find("freedict-redownload").is_some());
            assert!(window.try_find("freedict-delete-selected").is_some());
            assert!(window.try_find("freedict-redownload-eng-zho").is_some());
            assert!(window.try_find("freedict-delete-eng-zho").is_some());
            window.click("freedict-delete-eng-zho", cx);
        })
        .unwrap();
        cx.run_until_parked();

        assert!(!db_path.exists());
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("freedict-download").is_some());
            assert!(window.try_find("freedict-delete-selected").is_none());
            assert!(window.try_find("freedict-delete-eng-zho").is_none());
        })
        .unwrap();

        let _ = std::fs::remove_dir_all(dir);
    }
}
