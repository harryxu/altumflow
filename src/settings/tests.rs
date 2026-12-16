use gpui::{AnyWindowHandle, Entity, Focusable, TestAppContext, test::TestWindowExt};

use super::*;
use crate::translation::ProviderId;

async fn open_settings(
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<SettingsWindow>, Entity<AppSettings>) {
    open_settings_with(|cx| AppSettings::with_config(ConfigFile::default(), cx), cx).await
}

async fn open_settings_with(
    build: impl FnOnce(&mut Context<AppSettings>) -> AppSettings,
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<SettingsWindow>, Entity<AppSettings>) {
    let (settings, open) = cx.update(|cx| {
        gpui::init(cx);
        bind_keys(cx);
        let settings = cx.new(build);
        let state = settings.read(cx).window.clone();
        let open = AppSettings::open_window(settings.clone(), state, Section::General, cx);
        (settings, open)
    });
    let (handle, view) = open.await.unwrap();
    (handle, view, settings)
}

fn type_search(
    handle: AnyWindowHandle,
    view: &Entity<SettingsWindow>,
    query: &str,
    cx: &mut TestAppContext,
) {
    let view = view.clone();
    let query = query.to_owned();
    cx.update_window(handle, |_, window, cx| {
        let search_input = view.read(cx).search_input.clone();
        search_input.update(cx, |input, cx| input.clean(window, cx));
        search_input.focus_handle(cx).focus(window, cx);
        if !query.is_empty() {
            window.input(&query, cx);
        }
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui::test]
async fn search_filters_sidebar_and_auto_selects_matching_provider(cx: &mut TestAppContext) {
    let (handle, view, settings) = open_settings(cx).await;
    let font_size_slider = ("slider", cx.update(|cx| settings.read(cx).font_size_slider_id(cx)));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(font_size_slider).is_some());
        assert!(window.try_find("open-config-directory").is_some());
        assert!(window.try_find("provider-enabled-google").is_some());
        assert!(window.try_find("provider-enabled-bing").is_some());
    })
    .unwrap();

    type_search(handle, &view, "bing", cx);
    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find(font_size_slider).is_none());
        assert!(window.try_find("provider-enabled-google").is_none());
        assert!(window.try_find("provider-enabled-bing").is_some());
    })
    .unwrap();

    type_search(handle, &view, "", cx);
    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find(font_size_slider).is_some());
        assert!(window.try_find("open-config-directory").is_some());
        assert!(window.try_find("provider-enabled-google").is_some());
        assert!(window.try_find("provider-enabled-bing").is_some());
    })
    .unwrap();
}

#[gpui::test]
async fn search_filters_groups_within_general_and_google_pages(cx: &mut TestAppContext) {
    let (handle, view, settings) = open_settings(cx).await;
    let font_size_slider = ("slider", cx.update(|cx| settings.read(cx).font_size_slider_id(cx)));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();

    type_search(handle, &view, "font", cx);
    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find(font_size_slider).is_some());
        assert!(window.try_find("open-config-directory").is_some());
    })
    .unwrap();

    type_search(handle, &view, "folder", cx);
    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find(font_size_slider).is_none());
        assert!(window.try_find("open-config-directory").is_some());
    })
    .unwrap();

    type_search(handle, &view, "credentials", cx);
    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find("save-key").is_some());
        assert!(window.try_find("enable-translation").is_some());
        assert!(window.try_find("google-mode").is_none());
    })
    .unwrap();
}

#[gpui::test]
async fn search_no_results_and_escape_clears_before_closing(cx: &mut TestAppContext) {
    let (handle, view, settings) = open_settings(cx).await;
    let font_size_slider = ("slider", cx.update(|cx| settings.read(cx).font_size_slider_id(cx)));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();

    type_search(handle, &view, "zzzz-no-such-setting", cx);
    cx.update_window(handle, |_, window, cx| {
        assert!(window.try_find(font_size_slider).is_none());
        assert!(window.try_find("provider-enabled-google").is_none());
        assert!(window.try_find("provider-enabled-bing").is_none());
        window.press("escape", cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();

    cx.update_window(handle, |_, window, cx| {
        assert!(window.try_find(font_size_slider).is_some());
        assert!(window.try_find("provider-enabled-bing").is_some());
        window.press("escape", cx);
    })
    .unwrap();
    cx.run_until_parked();

    assert!(cx.update_window(handle, |_, _, _| ()).is_err());
}

#[gpui::test]
async fn sidebar_provider_switch_remains_interactive(cx: &mut TestAppContext) {
    let (handle, _, settings) = open_settings(cx).await;
    let bing = ProviderId("bing");
    let initial = cx.update(|cx| settings.read(cx).provider_enabled(bing, cx));

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("provider-enabled-bing", cx);
    })
    .unwrap();
    cx.run_until_parked();

    let toggled = cx.update(|cx| settings.read(cx).provider_enabled(bing, cx));
    assert_eq!(toggled, !initial);
}

#[gpui::test]
async fn ecdict_panel_shows_language_note_and_database_states(cx: &mut TestAppContext) {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("altumflow-settings-ecdict-{unique}"));
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("stardict.db");

    let (handle, view, _) = open_settings_with(
        |cx| {
            let config = ConfigFile::default();
            let providers = vec![ecdict::provider_settings_with_db_path(
                config.clone(),
                Some(db_path.clone()),
                cx,
            )];
            AppSettings::with_providers(config, providers, cx)
        },
        cx,
    )
    .await;

    type_search(handle, &view, "ecdict", cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("provider-enabled-ecdict").is_some());
        assert!(window.try_find("ecdict-download").is_some());
        assert!(window.try_find("ecdict-delete").is_none());
    })
    .unwrap();

    std::fs::write(&db_path, b"fixture-db").unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("ecdict-download").is_none());
        assert!(window.try_find("ecdict-redownload").is_some());
        assert!(window.try_find("ecdict-delete").is_some());
        window.click("ecdict-delete", cx);
    })
    .unwrap();
    cx.run_until_parked();

    assert!(!db_path.exists());
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("ecdict-download").is_some());
        assert!(window.try_find("ecdict-delete").is_none());
    })
    .unwrap();

    let _ = std::fs::remove_dir_all(dir);
}

#[gpui::test]
async fn provider_order_persists_and_normalizes_on_load(cx: &mut TestAppContext) {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("altumflow-settings-order-{unique}"));
    let config = ConfigFile::with_directory(dir.clone());
    config
        .save_section(
            &[],
            serde_json::json!({
                "translator_order": ["ecdict", "removed-provider", "google", "ecdict"]
            }),
        )
        .unwrap();

    let settings = cx.update(|cx| cx.new(|cx| AppSettings::with_config(config.clone(), cx)));
    let loaded = cx.update(|cx| settings.read(cx).provider_ids());
    assert_eq!(
        loaded,
        vec![
            ProviderId("ecdict"),
            ProviderId("google"),
            ProviderId("bing"),
            ProviderId("freedict"),
            #[cfg(target_os = "macos")]
            ProviderId("macos_dictionary"),
            #[cfg(target_os = "macos")]
            ProviderId("macos_translation"),
        ]
    );

    let moved = cx.update(|cx| {
        settings.update(cx, |settings, cx| {
            settings.move_provider(
                ProviderId("bing"),
                ProviderId("ecdict"),
                ProviderPlacement::Before,
                cx,
            )
        })
    });
    assert!(moved);

    // Repeating the same placement is a no-op.
    let moved_again = cx.update(|cx| {
        settings.update(cx, |settings, cx| {
            settings.move_provider(
                ProviderId("bing"),
                ProviderId("ecdict"),
                ProviderPlacement::Before,
                cx,
            )
        })
    });
    assert!(!moved_again);

    let reloaded = cx.update(|cx| {
        cx.new(|cx| AppSettings::with_config(config.clone(), cx))
            .read(cx)
            .provider_ids()
    });
    assert_eq!(
        reloaded,
        vec![
            ProviderId("bing"),
            ProviderId("ecdict"),
            ProviderId("google"),
            ProviderId("freedict"),
            #[cfg(target_os = "macos")]
            ProviderId("macos_dictionary"),
            #[cfg(target_os = "macos")]
            ProviderId("macos_translation"),
        ]
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[gpui::test]
async fn move_provider_preserves_disabled_provider_relative_position(cx: &mut TestAppContext) {
    let settings = cx.update(|cx| cx.new(|cx| AppSettings::with_config(ConfigFile::default(), cx)));
    assert_eq!(
        cx.update(|cx| settings.read(cx).provider_ids()),
        vec![
            ProviderId("google"),
            ProviderId("bing"),
            ProviderId("ecdict"),
            ProviderId("freedict"),
            #[cfg(target_os = "macos")]
            ProviderId("macos_dictionary"),
            #[cfg(target_os = "macos")]
            ProviderId("macos_translation"),
        ]
    );

    // Even when `bing` is disabled/hidden in the popup, moving `ecdict` before `google`
    // keeps `bing` right after `google`.
    cx.update(|cx| {
        settings.update(cx, |settings, cx| {
            assert!(settings.move_provider(
                ProviderId("ecdict"),
                ProviderId("google"),
                ProviderPlacement::Before,
                cx,
            ));
        });
    });

    assert_eq!(
        cx.update(|cx| settings.read(cx).provider_ids()),
        vec![
            ProviderId("ecdict"),
            ProviderId("google"),
            ProviderId("bing"),
            ProviderId("freedict"),
            #[cfg(target_os = "macos")]
            ProviderId("macos_dictionary"),
            #[cfg(target_os = "macos")]
            ProviderId("macos_translation"),
        ]
    );
}

#[gpui::test]
async fn settings_sidebar_reflects_reordered_providers_live(cx: &mut TestAppContext) {
    let (handle, _, settings) = open_settings(cx).await;
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let google_y = window.find("provider-enabled-google").bounds().origin.y;
        let bing_y = window.find("provider-enabled-bing").bounds().origin.y;
        let ecdict_y = window.find("provider-enabled-ecdict").bounds().origin.y;
        assert!(google_y < bing_y);
        assert!(bing_y < ecdict_y);
    })
    .unwrap();

    cx.update(|cx| {
        settings.update(cx, |settings, cx| {
            settings.move_provider(
                ProviderId("ecdict"),
                ProviderId("google"),
                ProviderPlacement::Before,
                cx,
            );
        });
    });
    cx.run_until_parked();

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let ecdict_y = window.find("provider-enabled-ecdict").bounds().origin.y;
        let google_y = window.find("provider-enabled-google").bounds().origin.y;
        let bing_y = window.find("provider-enabled-bing").bounds().origin.y;
        assert!(ecdict_y < google_y);
        assert!(google_y < bing_y);
    })
    .unwrap();
}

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

    let catalog = crate::translation::freedict::parse_catalog_json(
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
            let providers = vec![freedict::provider_settings_with_data_dir(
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

#[cfg(target_os = "macos")]
#[gpui::test]
async fn macos_cmd_w_closes_settings_window(cx: &mut TestAppContext) {
    let (handle, _, _) = open_settings_with(
        |cx| AppSettings::with_providers(ConfigFile::default(), vec![], cx),
        cx,
    )
    .await;
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("cmd-w", cx);
    })
    .unwrap();
    cx.run_until_parked();

    assert!(cx.update_window(handle, |_, _, _| ()).is_err());
}

#[derive(Default)]
struct FakeShortcutHost {
    state: std::sync::Mutex<FakeShortcutState>,
}

#[derive(Default)]
struct FakeShortcutState {
    last: Option<(
        crate::desktop::shortcut::GlobalShortcutAction,
        Option<crate::desktop::shortcut::GlobalShortcut>,
    )>,
    paused: bool,
    fail_next: bool,
}

impl crate::desktop::shortcut::GlobalShortcutHost for FakeShortcutHost {
    fn supports_in_app_binding(&self) -> bool {
        true
    }

    fn set_shortcut(
        &self,
        action: crate::desktop::shortcut::GlobalShortcutAction,
        shortcut: Option<crate::desktop::shortcut::GlobalShortcut>,
    ) -> anyhow::Result<()> {
        let mut state = self.state.lock().unwrap();
        if state.fail_next {
            state.fail_next = false;
            anyhow::bail!("Shortcut already in use");
        }
        state.last = Some((action, shortcut));
        Ok(())
    }

    fn set_paused(&self, paused: bool) {
        self.state.lock().unwrap().paused = paused;
    }
}

#[gpui::test]
async fn shortcut_recorder_updates_persists_clears_and_rolls_back_on_error(
    cx: &mut TestAppContext,
) {
    use crate::desktop::shortcut::{GlobalShortcut, GlobalShortcutAction};

    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("altumflow-settings-shortcut-{unique}"));
    let config = ConfigFile::with_directory(dir.clone());
    let host = Arc::new(FakeShortcutHost::default());

    let (handle, view, settings) = open_settings_with(
        {
            let config = config.clone();
            let host = host.clone();
            move |cx| AppSettings::with_providers_and_shortcut_host(config, vec![], host, cx)
        },
        cx,
    )
    .await;

    assert_eq!(
        cx.update(|cx| settings.read(cx).shortcut(GlobalShortcutAction::TranslateSelection, cx)),
        Some(GlobalShortcut::default_macos())
    );
    assert_eq!(
        cx.update(|cx| settings.read(cx).shortcut(GlobalShortcutAction::Translate, cx)),
        None
    );

    // Search matches both shortcut recorders.
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();
    type_search(handle, &view, "shortcut", cx);
    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find("shortcut-recorder-translate-selection").is_some());
        assert!(window.try_find("shortcut-recorder-translate").is_some());
    })
    .unwrap();
    type_search(handle, &view, "", cx);

    // Clicking recorder pauses global shortcuts; Escape cancels without closing Settings.
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("shortcut-recorder-translate-selection", cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert!(host.state.lock().unwrap().paused);

    cx.update_window(handle, |_, window, cx| {
        window.press("escape", cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!host.state.lock().unwrap().paused);
    assert!(cx.update_window(handle, |_, _, _| ()).is_ok());

    // Recording a new selection-translation shortcut updates host and persists to config.yml.
    let expected = GlobalShortcut::parse("cmd+shift+s").unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.click("shortcut-recorder-translate-selection", cx);
        window.render_frame(cx);
        window.press("cmd-shift-s", cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!host.state.lock().unwrap().paused);
    assert_eq!(
        host.state.lock().unwrap().last,
        Some((GlobalShortcutAction::TranslateSelection, Some(expected)))
    );
    assert_eq!(
        cx.update(|cx| settings.read(cx).shortcut(GlobalShortcutAction::TranslateSelection, cx)),
        Some(expected)
    );
    assert_eq!(
        config.load()["macos"]["shortcuts"]["translate_selection"].as_str(),
        Some("shift+cmd+s")
    );

    // Binding Open translation to the same shortcut is rejected as a conflict.
    cx.update_window(handle, |_, window, cx| {
        window.click("shortcut-recorder-translate", cx);
        window.render_frame(cx);
        window.press("cmd-shift-s", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| settings.read(cx).shortcut(GlobalShortcutAction::Translate, cx)),
        None
    );
    assert!(
        cx.update(|cx| settings.read(cx).shortcut_error(cx).map(str::to_owned))
            .as_deref()
            .is_some_and(|msg| msg.contains("already assigned"))
    );

    // Recording a distinct Open translation shortcut succeeds and persists.
    let open_only = GlobalShortcut::parse("ctrl+alt+o").unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.click("shortcut-recorder-translate", cx);
        window.render_frame(cx);
        window.press("ctrl-alt-o", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        host.state.lock().unwrap().last,
        Some((GlobalShortcutAction::Translate, Some(open_only)))
    );
    assert_eq!(
        cx.update(|cx| settings.read(cx).shortcut(GlobalShortcutAction::Translate, cx)),
        Some(open_only)
    );
    assert_eq!(
        config.load()["macos"]["shortcuts"]["translate"].as_str(),
        Some("ctrl+alt+o")
    );

    // Failed registration rolls back and shows an inline warning.
    host.state.lock().unwrap().fail_next = true;
    cx.update_window(handle, |_, window, cx| {
        window.click("shortcut-recorder-translate-selection", cx);
        window.render_frame(cx);
        window.press("ctrl-alt-d", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();
    assert_eq!(
        cx.update(|cx| settings.read(cx).shortcut_error(cx).map(str::to_owned))
            .as_deref(),
        Some("Shortcut already in use")
    );
    assert_eq!(
        cx.update(|cx| settings.read(cx).shortcut(GlobalShortcutAction::TranslateSelection, cx)),
        Some(expected)
    );

    // Clearing selection-translation removes its binding without touching Open translation.
    cx.update_window(handle, |_, window, cx| {
        window.click("shortcut-clear-translate-selection", cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert_eq!(
        host.state.lock().unwrap().last,
        Some((GlobalShortcutAction::TranslateSelection, None))
    );
    assert_eq!(
        cx.update(|cx| settings.read(cx).shortcut(GlobalShortcutAction::TranslateSelection, cx)),
        None
    );
    assert_eq!(
        cx.update(|cx| settings.read(cx).shortcut(GlobalShortcutAction::Translate, cx)),
        Some(open_only)
    );

    let (reloaded_sel, reloaded_open) = cx.update(|cx| {
        let reloaded = cx.new(|cx| {
            AppSettings::with_providers_and_shortcut_host(config.clone(), vec![], host.clone(), cx)
        });
        let r = reloaded.read(cx);
        (
            r.shortcut(GlobalShortcutAction::TranslateSelection, cx),
            r.shortcut(GlobalShortcutAction::Translate, cx),
        )
    });
    assert_eq!(reloaded_sel, None);
    assert_eq!(reloaded_open, Some(open_only));

    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(target_os = "macos")]
#[gpui::test]
async fn macos_dictionary_panel_toggles_backend_and_matches_search(cx: &mut TestAppContext) {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("altumflow-settings-macos-dict-{unique}"));
    let config = ConfigFile::with_directory(dir.clone());
    let id = ProviderId("macos_dictionary");

    let (handle, view, settings) = open_settings_with(
        {
            let config = config.clone();
            move |cx| {
                let providers = vec![macos_dictionary::provider_settings(config.clone(), cx)];
                AppSettings::with_providers(config, providers, cx)
            }
        },
        cx,
    )
    .await;

    assert!(cx.update(|cx| settings.read(cx).provider_enabled(id, cx)));
    assert!(cx.update(|cx| settings.read(cx).backend(id, cx).is_some()));

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();
    type_search(handle, &view, "dictionary", cx);
    cx.update_window(handle, |_, window, cx| {
        assert!(window.try_find("provider-enabled-macos_dictionary").is_some());
        assert!(window.try_find("macos-dictionary-open-app").is_some());
        window.click("provider-enabled-macos_dictionary", cx);
    })
    .unwrap();
    cx.run_until_parked();

    assert!(!cx.update(|cx| settings.read(cx).provider_enabled(id, cx)));
    assert!(cx.update(|cx| settings.read(cx).backend(id, cx).is_none()));
    assert_eq!(
        config.load()["translators"]["macos_dictionary"]["enabled"].as_bool(),
        Some(false)
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(target_os = "macos")]
#[gpui::test]
async fn macos_translation_panel_toggles_backend_matches_search_and_checks_packs(
    cx: &mut TestAppContext,
) {
    use crate::translation::{Language, macos_translation::LanguagePackStatus};

    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("altumflow-settings-macos-trans-{unique}"));
    let config = ConfigFile::with_directory(dir.clone());
    let id = ProviderId("macos_translation");

    let (handle, view, settings) = open_settings_with(
        {
            let config = config.clone();
            move |cx| {
                let providers = vec![macos_translation::provider_settings_with_checker(
                    config.clone(),
                    |src, dst| match (src, dst) {
                        (Language::English, Language::Chinese) => LanguagePackStatus::Installed,
                        _ => LanguagePackStatus::Supported,
                    },
                    cx,
                )];
                AppSettings::with_providers(config, providers, cx)
            }
        },
        cx,
    )
    .await;

    assert!(cx.update(|cx| settings.read(cx).provider_enabled(id, cx)));
    assert!(cx.update(|cx| settings.read(cx).backend(id, cx).is_some()));

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();
    type_search(handle, &view, "translation framework", cx);
    cx.update_window(handle, |_, window, cx| {
        assert!(window.try_find("provider-enabled-macos_translation").is_some());
        assert!(window.try_find("macos-translation-open-settings").is_some());
        assert!(window.try_find("macos-translation-refresh").is_some());
        window.click("macos-translation-refresh", cx);
        window.click("provider-enabled-macos_translation", cx);
    })
    .unwrap();
    cx.run_until_parked();

    assert!(!cx.update(|cx| settings.read(cx).provider_enabled(id, cx)));
    assert!(cx.update(|cx| settings.read(cx).backend(id, cx).is_none()));
    assert_eq!(
        config.load()["translators"]["macos_translation"]["enabled"].as_bool(),
        Some(false)
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[gpui::test]
async fn ui_theme_defaults_to_system_switches_live_and_persists(cx: &mut TestAppContext) {
    use gpui::component::{ActiveTheme, ThemeMode};

    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("altumflow-settings-theme-{unique}"));
    let config = ConfigFile::with_directory(dir.clone());

    let (handle, view, settings) = open_settings_with(
        {
            let config = config.clone();
            move |cx| AppSettings::with_config(config, cx)
        },
        cx,
    )
    .await;

    assert_eq!(
        cx.update(|cx| settings.read(cx).theme(cx)),
        ThemePreference::System
    );

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("ui-theme-system").is_some());
        assert!(window.try_find("ui-theme-light").is_some());
        assert!(window.try_find("ui-theme-dark").is_some());
        window.click("ui-theme-dark", cx);
    })
    .unwrap();
    cx.run_until_parked();

    assert_eq!(
        cx.update(|cx| settings.read(cx).theme(cx)),
        ThemePreference::Dark
    );
    assert_eq!(cx.update(|cx| cx.theme().mode), ThemeMode::Dark);
    assert_eq!(config.load()["appearance"]["theme"].as_str(), Some("dark"));

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("ui-theme-light", cx);
    })
    .unwrap();
    cx.run_until_parked();

    assert_eq!(
        cx.update(|cx| settings.read(cx).theme(cx)),
        ThemePreference::Light
    );
    assert_eq!(cx.update(|cx| cx.theme().mode), ThemeMode::Light);
    assert_eq!(config.load()["appearance"]["theme"].as_str(), Some("light"));

    // Reloading settings from the same config directory restores the saved theme.
    let reloaded = cx.update(|cx| cx.new(|cx| AppSettings::with_config(config.clone(), cx)));
    assert_eq!(
        cx.update(|cx| reloaded.read(cx).theme(cx)),
        ThemePreference::Light
    );

    // Search filters directly to the Theme control inside Appearance.
    let font_size_slider = ("slider", cx.update(|cx| settings.read(cx).font_size_slider_id(cx)));
    type_search(handle, &view, "dark", cx);
    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find("ui-theme-dark").is_some());
        assert!(window.try_find(font_size_slider).is_none());
    })
    .unwrap();

    // Switching back to System follows the window's system appearance.
    cx.update_window(handle, |_, window, cx| {
        let system_mode = ThemeMode::from(window.appearance());
        window.click("ui-theme-system", cx);
        assert_eq!(cx.theme().mode, system_mode);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| settings.read(cx).theme(cx)),
        ThemePreference::System
    );
    assert_eq!(
        config.load()["appearance"]["theme"].as_str(),
        Some("system")
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[gpui::test]
async fn launch_at_login_checkbox_toggles_autostart_handles_errors_and_matches_search(
    cx: &mut TestAppContext,
) {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    struct FakeAutostartHost {
        enabled: AtomicBool,
        fail: AtomicBool,
    }

    impl crate::desktop::AutostartHost for FakeAutostartHost {
        fn is_enabled(&self) -> bool {
            self.enabled.load(Ordering::SeqCst)
        }

        fn set_enabled(&self, enabled: bool) -> anyhow::Result<()> {
            if self.fail.load(Ordering::SeqCst) {
                anyhow::bail!("permission denied");
            }
            self.enabled.store(enabled, Ordering::SeqCst);
            Ok(())
        }
    }

    let autostart_host = Arc::new(FakeAutostartHost {
        enabled: AtomicBool::new(false),
        fail: AtomicBool::new(false),
    });

    let (handle, view, settings) = open_settings_with(
        {
            let autostart_host = autostart_host.clone();
            move |cx| {
                AppSettings::with_providers_and_hosts(
                    ConfigFile::default(),
                    vec![],
                    crate::desktop::system_shortcut_host(),
                    autostart_host,
                    cx,
                )
            }
        },
        cx,
    )
    .await;

    assert!(!cx.update(|cx| settings.read(cx).launch_at_login(cx)));

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("launch-at-login").is_some());
    })
    .unwrap();

    // Search filters directly to the Startup group and brings it into view.
    let font_size_slider = ("slider", cx.update(|cx| settings.read(cx).font_size_slider_id(cx)));
    type_search(handle, &view, "login", cx);
    cx.update_window(handle, |_, window, cx| {
        assert!(window.try_find("launch-at-login").is_some());
        assert!(window.try_find(font_size_slider).is_none());
        window.click("launch-at-login", cx);
    })
    .unwrap();
    cx.run_until_parked();

    assert!(cx.update(|cx| settings.read(cx).launch_at_login(cx)));
    assert!(autostart_host.enabled.load(Ordering::SeqCst));

    // When the OS rejects a change, keep the current state and record the error.
    autostart_host.fail.store(true, Ordering::SeqCst);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("launch-at-login", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(cx.update(|cx| settings.read(cx).launch_at_login(cx)));
    assert_eq!(
        cx.update(|cx| settings.read(cx).autostart_error(cx).map(str::to_owned)),
        Some("permission denied".to_owned())
    );

    // Turning off succeeds once the error clears.
    autostart_host.fail.store(false, Ordering::SeqCst);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("launch-at-login", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!cx.update(|cx| settings.read(cx).launch_at_login(cx)));
    assert_eq!(
        cx.update(|cx| settings.read(cx).autostart_error(cx).map(str::to_owned)),
        None
    );
    assert!(!autostart_host.enabled.load(Ordering::SeqCst));
}

#[gpui::test]
async fn show_tray_icon_checkbox_defaults_to_checked_persists_and_matches_search(
    cx: &mut TestAppContext,
) {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("altumflow-settings-tray-{unique}"));
    let config = ConfigFile::with_directory(dir.clone());

    let (handle, view, settings) = open_settings_with(
        {
            let config = config.clone();
            move |cx| AppSettings::with_config(config, cx)
        },
        cx,
    )
    .await;

    assert!(cx.update(|cx| settings.read(cx).show_tray_icon(cx)));

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("show-tray-icon").is_some());
    })
    .unwrap();

    type_search(handle, &view, "tray", cx);
    cx.update_window(handle, |_, window, cx| {
        assert!(window.try_find("show-tray-icon").is_some());
        assert!(window.try_find("launch-at-login").is_none());
        window.click("show-tray-icon", cx);
    })
    .unwrap();
    cx.run_until_parked();

    assert!(!cx.update(|cx| settings.read(cx).show_tray_icon(cx)));
    assert_eq!(
        config.load()["appearance"]["show_tray_icon"].as_bool(),
        Some(false)
    );

    // Reloading settings from the same config directory restores the saved value.
    let reloaded = cx.update(|cx| cx.new(|cx| AppSettings::with_config(config.clone(), cx)));
    assert!(!cx.update(|cx| reloaded.read(cx).show_tray_icon(cx)));

    // Re-checking restores it to true.
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("show-tray-icon", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(cx.update(|cx| settings.read(cx).show_tray_icon(cx)));
    assert_eq!(
        config.load()["appearance"]["show_tray_icon"].as_bool(),
        Some(true)
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[gpui::test]
async fn font_size_slider_adjusts_between_16_and_32_and_persists(cx: &mut TestAppContext) {
    use gpui::px;

    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("altumflow-settings-font-size-{unique}"));
    let config = ConfigFile::with_directory(dir.clone());

    let (handle, view, settings) = open_settings_with(
        {
            let config = config.clone();
            move |cx| AppSettings::with_config(config, cx)
        },
        cx,
    )
    .await;

    assert_eq!(cx.update(|cx| settings.read(cx).font_size(cx)), px(20.));

    // Filter to Font size so the slider is in view, then click the center of the slider (~24 px).
    let font_size_slider = ("slider", cx.update(|cx| settings.read(cx).font_size_slider_id(cx)));
    type_search(handle, &view, "font", cx);
    cx.update_window(handle, |_, window, cx| {
        assert!(window.try_find(font_size_slider).is_some());
        window.click(font_size_slider, cx);
    })
    .unwrap();
    cx.run_until_parked();

    let updated = cx.update(|cx| settings.read(cx).font_size(cx));
    assert!(
        (px(22.)..=px(26.)).contains(&updated),
        "expected slider center click near 24px, got {updated:?}"
    );
    let saved = config.load()["appearance"]["font_size"]
        .as_u64()
        .expect("font_size saved to config.yml");
    assert_eq!(px(saved as f32), updated);

    // Persisted values anywhere in 16..=32 reload cleanly; out-of-range values fall back to 20.
    config
        .save_section(&["appearance"], serde_json::json!({ "font_size": 32 }))
        .unwrap();
    let reloaded = cx.update(|cx| cx.new(|cx| AppSettings::with_config(config.clone(), cx)));
    assert_eq!(cx.update(|cx| reloaded.read(cx).font_size(cx)), px(32.));

    config
        .save_section(&["appearance"], serde_json::json!({ "font_size": 16 }))
        .unwrap();
    let reloaded_min = cx.update(|cx| cx.new(|cx| AppSettings::with_config(config.clone(), cx)));
    assert_eq!(cx.update(|cx| reloaded_min.read(cx).font_size(cx)), px(16.));

    config
        .save_section(&["appearance"], serde_json::json!({ "font_size": 40 }))
        .unwrap();
    let reloaded_invalid = cx.update(|cx| cx.new(|cx| AppSettings::with_config(config.clone(), cx)));
    assert_eq!(
        cx.update(|cx| reloaded_invalid.read(cx).font_size(cx)),
        px(20.)
    );

    let _ = std::fs::remove_dir_all(dir);
}

pub(crate) fn choose_speech_provider(handle: AnyWindowHandle, label: &str, cx: &mut TestAppContext) {
    use altumflow::speech::settings::SpeechSettings;
    let providers = SpeechPreferences::load(ConfigFile::default(), &serde_json::Value::Null)
        .providers();
    let index = |name: &str| {
        std::iter::once("None")
            .chain(providers.iter().map(|p| p.name))
            .position(|choice| choice == name)
            .unwrap()
    };
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let current = index(window.find("speech-providers").value().unwrap());
        let target = index(label);
        window.click("speech-providers", cx);
        for _ in 0..current.abs_diff(target) {
            window.press(if current < target { "down" } else { "up" }, cx);
        }
        window.press("enter", cx);
    })
    .unwrap();
    // Select defers its confirmation until the list update has finished.
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("speech-providers").value(), Some(label));
    })
    .unwrap();
}

#[cfg(target_os = "macos")]
#[gpui::test]
async fn macos_speech_saves_the_rate_and_invalidates_the_session(cx: &mut TestAppContext) {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("altumflow-macos-speech-{unique}"));
    let config = ConfigFile::with_directory(dir.clone());
    let (handle, view, settings) =
        open_settings_with(|cx| AppSettings::with_config(config.clone(), cx), cx).await;
    type_search(handle, &view, "macOS Speech", cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("speech-providers").value(), Some("macOS Speech"));
        assert_eq!(window.find("macos-speech-rate-0.75").label(), Some("Slow"));
        assert_eq!(window.find("macos-speech-rate-1").label(), Some("Normal"));
        assert_eq!(window.find("macos-speech-rate-1.25").label(), Some("Fast"));
        window.click("macos-speech-open-settings", cx);
    })
    .unwrap();
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("x-apple.systempreferences:com.apple.preference.universalaccess?SpokenContent")
    );
    choose_speech_provider(handle, "None", cx);
    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find("macos-speech-rate-1").is_none());
    })
    .unwrap();
    choose_speech_provider(handle, "macOS Speech", cx);
    cx.update_window(handle, |_, window, _| {
        assert_eq!(window.find("macos-speech-rate-1").checked(), Some(true));
    })
    .unwrap();
    let changed = Rc::new(Cell::new(false));
    view.update(cx, |_, cx| {
        let changed = changed.clone();
        cx.subscribe(&settings, move |_, _, _: &SpeechChanged, _| {
            changed.set(true)
        })
        .detach();
    });
    cx.update_window(handle, |_, window, cx| {
        window.click("macos-speech-rate-0.75", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(changed.get());
    let saved = config.load();
    assert_eq!(saved["speech"]["provider"], "macos-speech");
    assert_eq!(saved["speech"]["macos-speech"]["rate"], 0.75);
    let (restored, view, _) =
        open_settings_with(|cx| AppSettings::with_config(config.clone(), cx), cx).await;
    type_search(restored, &view, "speech", cx);
    cx.update_window(restored, |_, window, _| {
        assert_eq!(window.find("macos-speech-rate-0.75").checked(), Some(true));
    })
    .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(debug_assertions)]
#[gpui::test]
async fn speech_persists_the_selected_provider_and_its_own_settings(cx: &mut TestAppContext) {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("altumflow-speech-{unique}"));
    let config = ConfigFile::with_directory(dir.clone());
    let (handle, view, settings) =
        open_settings_with(|cx| AppSettings::with_config(config.clone(), cx), cx).await;
    type_search(handle, &view, "speech", cx);
    choose_speech_provider(handle, "Mock local model", cx);
    cx.update_window(handle, |_, window, cx| {
        assert!(settings.read(cx).open_speech_session(cx).is_err());
        window.click("mock-model-toggle", cx);
        assert!(settings.read(cx).open_speech_session(cx).is_ok());
    })
    .unwrap();
    choose_speech_provider(handle, "Mock local API", cx);
    cx.update_window(handle, |_, window, cx| {
        assert!(window.try_find("mock-model-toggle").is_none());
        assert!(settings.read(cx).open_speech_session(cx).is_err());
        window.click("mock-endpoint", cx);
        window.input("http://localhost:8080", cx);
        window.click("mock-api-save", cx);
        assert!(settings.read(cx).open_speech_session(cx).is_ok());
    })
    .unwrap();

    let saved = config.load();
    assert_eq!(saved["speech"]["provider"], "mock-api");
    assert_eq!(saved["speech"]["mock-model"]["downloaded"], true);
    assert_eq!(
        saved["speech"]["mock-api"]["endpoint"],
        "http://localhost:8080"
    );
    cx.update(|cx| {
        let restored = cx.new(|cx| AppSettings::with_config(config.clone(), cx));
        assert!(restored.read(cx).open_speech_session(cx).is_ok());
    });
    choose_speech_provider(handle, "Mock local model", cx);
    assert!(cx.update(|cx| settings.read(cx).open_speech_session(cx).is_ok()));
    choose_speech_provider(handle, "None", cx);
    assert!(cx.update(|cx| settings.read(cx).open_speech_session(cx).is_err()));
    assert!(config.load()["speech"]["provider"].is_null());
    cx.update(|cx| {
        let restored = cx.new(|cx| AppSettings::with_config(config.clone(), cx));
        assert!(restored.read(cx).open_speech_session(cx).is_err());
    });
    std::fs::remove_dir_all(dir).unwrap();
}

#[gpui::test]
async fn speech_link_clears_an_unrelated_search_in_the_existing_window(cx: &mut TestAppContext) {
    let (settings, open) = cx.update(|cx| {
        gpui::init(cx);
        bind_keys(cx);
        let settings = cx.new(|cx| AppSettings::with_config(ConfigFile::default(), cx));
        let open = AppSettings::open(settings.clone(), cx);
        (settings, open)
    });
    assert!(open.await);
    let handle = cx.windows()[0];
    let view = cx
        .update_window(handle, |_, window, cx| {
            gpui::base::Root::read(window, cx)
                .view()
                .clone()
                .downcast::<SettingsWindow>()
                .ok()
                .unwrap()
        })
        .unwrap();
    type_search(handle, &view, "font", cx);
    let open = cx.update(|cx| AppSettings::open_speech(settings.clone(), cx));
    assert!(open.await);
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let view = view.read(cx);
        assert!(view.search_input.read(cx).value().is_empty());
        assert!(view.selected == Section::Speech);
        assert!(window.try_find("open-config-directory").is_none());
    })
    .unwrap();
}

#[gpui::test]
async fn piper_panel_lists_downloads_for_each_source_language(cx: &mut TestAppContext) {
    let (handle, view, _) = open_settings(cx).await;
    type_search(handle, &view, "Piper", cx);
    choose_speech_provider(handle, "Piper", cx);
    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find("piper-install").is_some());
        for voice in altumflow::speech::piper::VOICES {
            assert!(
                window
                    .try_find(format!("piper-download-{}", voice.id))
                    .is_some()
            );
            assert!(
                window
                    .try_find(format!("piper-card-{}", voice.id))
                    .is_some()
            );
        }
        assert!(window.try_find("piper-progress").is_none());
    })
    .unwrap();
    choose_speech_provider(handle, "None", cx);
    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find("piper-install").is_none());
    })
    .unwrap();
}

#[gpui::test]
async fn edge_speech_restores_rates_and_each_language_voice(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let config = ConfigFile::with_directory(dir.path().to_owned());
    let (handle, view, settings) =
        open_settings_with(|cx| AppSettings::with_config(config.clone(), cx), cx).await;
    type_search(handle, &view, "Edge TTS", cx);
    choose_speech_provider(handle, "Microsoft Edge TTS", cx);
    let changes = std::rc::Rc::new(std::cell::Cell::new(0));
    view.update(cx, |_, cx| {
        let changes = changes.clone();
        cx.subscribe(&settings, move |_, _, _: &SpeechChanged, _| {
            changes.set(changes.get() + 1);
        })
        .detach();
    });
    cx.update_window(handle, |_, window, cx| {
        assert!(window.try_find("edge-refresh").is_some());
        for language in altumflow::Language::ALL {
            let id = format!("edge-voice-{}", language.name());
            assert!(window.try_find(id).is_some());
        }
        assert_eq!(window.find("edge-rate-1").checked(), Some(true));
        assert_eq!(window.find("edge-voice-English").value(), Some("Jenny (en-US)"));
        window.click("edge-rate-1.25", cx);
        window.click("edge-voice-English", cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(changes.get(), 2);
    let saved = config.load();
    assert_eq!(saved["speech"]["provider"], "edge-tts");
    assert_eq!(saved["speech"]["edge-tts"]["rate"], 1.25);
    assert_eq!(saved["speech"]["edge-tts"]["voices"]["English"], "en-US-GuyNeural");
    let (restored, view, _) =
        open_settings_with(|cx| AppSettings::with_config(config.clone(), cx), cx).await;
    type_search(restored, &view, "Speech", cx);
    cx.update_window(restored, |_, window, _| {
        assert_eq!(window.find("edge-rate-1.25").checked(), Some(true));
        assert_eq!(window.find("edge-voice-English").value(), Some("Guy (en-US)"));
        assert_eq!(window.find("edge-voice-Chinese").value(), Some("Xiaoxiao (zh-CN)"));
    })
    .unwrap();
}
