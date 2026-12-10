use gpui::{AnyWindowHandle, Entity, Focusable, TestAppContext, test::TestWindowExt};

use super::*;

async fn open_settings(
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, Entity<SettingsWindow>, Entity<AppSettings>) {
    let (settings, open) = cx.update(|cx| {
        gpui::init(cx);
        bind_keys(cx);
        let settings = cx.new(|cx| AppSettings::with_config(ConfigFile::default(), cx));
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
    let (handle, view, _) = open_settings(cx).await;
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(("font-size", 20usize)).is_some());
        assert!(window.try_find("open-config-directory").is_some());
        assert!(
            window
                .try_find(("provider-enabled", Provider::Google.index()))
                .is_some()
        );
        assert!(
            window
                .try_find(("provider-enabled", Provider::Bing.index()))
                .is_some()
        );
    })
    .unwrap();

    type_search(handle, &view, "bing", cx);
    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find(("font-size", 20usize)).is_none());
        assert!(
            window
                .try_find(("provider-enabled", Provider::Google.index()))
                .is_none()
        );
        assert!(
            window
                .try_find(("provider-enabled", Provider::Bing.index()))
                .is_some()
        );
    })
    .unwrap();

    type_search(handle, &view, "", cx);
    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find(("font-size", 20usize)).is_some());
        assert!(window.try_find("open-config-directory").is_some());
        assert!(
            window
                .try_find(("provider-enabled", Provider::Google.index()))
                .is_some()
        );
        assert!(
            window
                .try_find(("provider-enabled", Provider::Bing.index()))
                .is_some()
        );
    })
    .unwrap();
}

#[gpui::test]
async fn search_filters_groups_within_general_and_google_pages(cx: &mut TestAppContext) {
    let (handle, view, _) = open_settings(cx).await;
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();

    type_search(handle, &view, "font", cx);
    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find(("font-size", 20usize)).is_some());
        assert!(window.try_find("open-config-directory").is_none());
    })
    .unwrap();

    type_search(handle, &view, "folder", cx);
    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find(("font-size", 20usize)).is_none());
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
    let (handle, view, _) = open_settings(cx).await;
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();

    type_search(handle, &view, "zzzz-no-such-setting", cx);
    cx.update_window(handle, |_, window, cx| {
        assert!(window.try_find(("font-size", 20usize)).is_none());
        assert!(
            window
                .try_find(("provider-enabled", Provider::Google.index()))
                .is_none()
        );
        assert!(
            window
                .try_find(("provider-enabled", Provider::Bing.index()))
                .is_none()
        );
        window.press("escape", cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();

    cx.update_window(handle, |_, window, cx| {
        assert!(window.try_find(("font-size", 20usize)).is_some());
        assert!(
            window
                .try_find(("provider-enabled", Provider::Bing.index()))
                .is_some()
        );
        window.press("escape", cx);
    })
    .unwrap();
    cx.run_until_parked();

    assert!(cx.update_window(handle, |_, _, _| ()).is_err());
}

#[gpui::test]
async fn sidebar_provider_switch_remains_interactive(cx: &mut TestAppContext) {
    let (handle, _, settings) = open_settings(cx).await;
    let initial = cx.update(|cx| settings.read(cx).provider_enabled(Provider::Bing, cx));

    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click(("provider-enabled", Provider::Bing.index()), cx);
    })
    .unwrap();
    cx.run_until_parked();

    let toggled = cx.update(|cx| settings.read(cx).provider_enabled(Provider::Bing, cx));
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

    let (handle, view, settings) = open_settings(cx).await;
    cx.update(|cx| {
        let ecdict = settings.read(cx).ecdict.clone();
        ecdict.update(cx, |ecdict, cx| {
            ecdict.set_db_path_for_test(Some(db_path.clone()), cx);
        });
    });

    type_search(handle, &view, "ecdict", cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .try_find(("provider-enabled", Provider::Ecdict.index()))
                .is_some()
        );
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
