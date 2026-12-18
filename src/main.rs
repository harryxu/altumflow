extern crate gpui_kit as gpui;

mod desktop;
mod popup;
mod settings;
mod translation;
mod ui;
mod update;

use std::{
    cell::RefCell,
    env,
    rc::Rc,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, bail};
use desktop::{Command, Instance, Selection};
use gpui::{AnyWindowHandle, AppContext as _, QuitMode, SharedString, WeakEntity, px};
use popup::{Popup, PopupSession};
use settings::AppSettings;

fn main() -> Result<()> {
    let mut arguments = env::args().skip(1);
    let argument = arguments.next();
    let command = match argument.as_deref() {
        None | Some("serve") => None,
        Some("translate") => Some(match arguments.next().as_deref() {
            None => Command::Translate,
            Some("-s") => Command::TranslateSelection,
            Some(argument) => bail!("Unknown translate option {argument}. Run altumflow --help."),
        }),
        Some("quit") => Some(Command::Quit),
        Some("--help" | "-h") => {
            println!(
                "Altumflow\n\nUsage: altumflow [serve | translate [-s] | quit]\n\n\
                 translate      Open the popup for manual input\n\
                 translate -s   Open the popup with the current selection"
            );
            return Ok(());
        }
        Some(argument) => bail!("Unknown argument {argument}. Run altumflow --help."),
    };
    if arguments.next().is_some() {
        bail!("Unexpected extra argument. Run altumflow --help.");
    }

    let Some(instance) = Instance::acquire(command).context("Could not start Altumflow")? else {
        return Ok(());
    };

    let (sender, receiver) = async_channel::bounded(16);
    instance.listen(sender.clone())?;
    if let Some(command) = command {
        sender.try_send(command)?;
    }
    if env::var_os("ALTUMFLOW_NO_PORTAL").is_none() {
        desktop::register_shortcut(sender.clone());
    }
    let reopen_sender = sender.clone();
    let app = gpui::application()
        .with_assets(ui::AppAssets)
        .with_quit_mode(QuitMode::Explicit);
    app.on_reopen(move |cx| {
        if cx.windows().is_empty() {
            let _ = reopen_sender.try_send(Command::Translate);
        }
    });
    app.run(move |cx| {
            if env::var_os("ALTUMFLOW_TRACE").is_some() {
                eprintln!("compositor={}", cx.compositor_name());
            }
            crate::ui::init(cx);
            let text_system = cx.text_system().clone();
            cx.background_executor()
                .spawn(async move {
                    // GPUI Kit measures an empty indent when first wrapping the
                    // source textarea. Warm that font fallback during startup.
                    gpui::WindowTextSystem::new(text_system).layout_line("", px(14.), &[], None);
                    trim_heap();
                })
                .detach();
            let pending_trim: Rc<RefCell<Option<gpui::Task<()>>>> = Rc::new(RefCell::new(None));
            cx.on_window_closed({
                let pending_trim = pending_trim.clone();
                move |cx, _| {
                    if !cx.windows().is_empty() {
                        return;
                    }
                    let trim_task = cx.spawn(async move |cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(250))
                            .await;
                        if cx.update(|cx| cx.windows().is_empty()) {
                            cx.background_executor().spawn(async { trim_heap() }).await;
                        }
                    });
                    *pending_trim.borrow_mut() = Some(trim_task);
                }
            })
            .detach();
            Popup::bind_keys(cx);
            settings::bind_keys(cx);
            let settings = cx.new(AppSettings::load);
            let initial_shortcuts = settings.read(cx).global_shortcuts(cx);
            let show_tray_icon = settings.read(cx).show_tray_icon(cx);
            desktop::start_shortcuts(sender.clone(), &initial_shortcuts);
            update::Updates::start(settings.read(cx).updates.clone(), sender.clone(), cx);
            desktop::start_tray(sender, show_tray_icon, cx);
            let auto_dismiss =
                env::var_os("ALTUMFLOW_KEEP_POPUP_OPEN").as_deref() != Some("1".as_ref());
            let popup_host = desktop::system_popup_host();
            cx.spawn(async move |cx| {
                let _instance = instance;
                let session = Rc::new(RefCell::new(PopupSession::default()));
                let mut popup: Option<(AnyWindowHandle, WeakEntity<Popup>)> = None;
                let mut selection = Selection::default();
                while let Ok(command) = receiver.recv().await {
                    let started = Instant::now();
                    if env::var_os("ALTUMFLOW_TRACE").is_some() {
                        eprintln!("trigger received");
                    }
                    let source = match command {
                        Command::Translate => Ok(None),
                        Command::TranslateSelection => {
                            let (reader, result) = cx
                                .background_executor()
                                .spawn(async move {
                                    let result = selection.capture();
                                    (selection, result)
                                })
                                .await;
                            selection = reader;
                            result.map_err(|error| SharedString::from(error.to_string()))
                        }
                        Command::OpenSettings | Command::OpenAbout | Command::CheckUpdates => {
                            cx.update(|cx| {
                                cx.activate(true);
                                if command == Command::CheckUpdates {
                                    let updates = settings.read(cx).updates.clone();
                                    if !updates.read(cx).available() {
                                        updates.update(cx, |updates, cx| updates.check(true, cx));
                                    }
                                }
                                if command != Command::OpenSettings {
                                    AppSettings::open_about(settings.clone(), cx)
                                } else {
                                    AppSettings::open(settings.clone(), cx)
                                }
                            })
                            .await;
                            continue;
                        }
                        Command::Quit => {
                            cx.update(|_| {
                                desktop::shutdown_shortcuts();
                                desktop::shutdown_tray();
                            });
                            cx.background_executor()
                                .spawn(async { desktop::cleanup_popup() })
                                .await;
                            #[cfg(target_os = "linux")]
                            {
                                let restart = cx.update(|cx| {
                                    let updates = settings.read(cx).updates.clone();
                                    updates.update(cx, |updates, _| updates.restart.take())
                                });
                                if let Some(restart) = restart {
                                    drop(_instance);
                                    if let Err(error) = restart.restart() {
                                        eprintln!("Could not restart Altumflow. {error}");
                                    }
                                }
                            }
                            cx.update(|cx| cx.quit());
                            break;
                        }
                    };

                    if let Some((handle, view)) = &popup
                        && let Some(view) = view.upgrade()
                        && let Ok(active) =
                            handle.update(cx, |_, window, _| window.is_window_active())
                    {
                        let focused = active
                            || cx
                                .background_executor()
                                .spawn(async { desktop::focus_popup() })
                                .await;
                        let mode = cx.update(|cx| settings.read(cx).popup_mode());
                        if (focused || mode != desktop::PopupMode::Popup)
                            && handle
                                .update(cx, |_, window, cx| {
                                    if !focused {
                                        window.activate_window();
                                    }
                                    view.update(cx, |popup, cx| {
                                        popup.replace(source.clone(), started, window, cx)
                                    });
                                })
                                .is_ok()
                        {
                            continue;
                        }
                        // Wayland compositors can decline to focus an existing window.
                        // Reopen on the active desktop when focusing it did not work.
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                    let mode = cx.update(|cx| settings.read(cx).popup_mode());
                    if let Err(error) = cx
                        .background_executor()
                        .spawn(async move {
                            desktop::prepare_popup(mode.auto_dismiss(auto_dismiss), mode.is_pinned())
                        })
                        .await
                    {
                        eprintln!("Could not prepare the translation popup. {error}");
                    }
                    match cx
                        .update(|cx| {
                            cx.activate(true);
                            Popup::open(
                                source,
                                session.clone(),
                                settings.clone(),
                                popup_host.clone(),
                                started,
                                auto_dismiss,
                                cx,
                            )
                        })
                        .await
                    {
                        Ok((window, view)) => popup = Some((window, view.downgrade())),
                        Err(error) => eprintln!("Could not open the translation popup. {error}"),
                    }
                }
            })
            .detach();
        });

    Ok(())
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn trim_heap() {
    unsafe extern "C" {
        fn malloc_trim(pad: usize) -> std::ffi::c_int;
    }
    // SAFETY: `malloc_trim(0)` is thread-safe in glibc and releases free
    // heap pages back to the OS without invalidating live allocations.
    unsafe {
        malloc_trim(0);
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn trim_heap() {}
