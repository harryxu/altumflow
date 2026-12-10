extern crate gpui_kit as gpui;

mod desktop;
mod popup;
mod settings;
mod translation;
mod ui;

use std::{
    cell::{Cell, RefCell},
    env,
    rc::Rc,
    time::Instant,
};

use anyhow::{Context as _, Result, bail};
use desktop::{Command, Instance, Selection};
use gpui::{AnyWindowHandle, AppContext as _, QuitMode, SharedString, WeakEntity, px, size};
use popup::{Popup, PopupPreferences};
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
    gpui::application()
        .with_assets(gpui::assets::AllAssets)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            if env::var_os("ALTUMFLOW_TRACE").is_some() {
                eprintln!("compositor={}", cx.compositor_name());
            }
            gpui::init(cx);
            let text_system = cx.text_system().clone();
            cx.background_executor()
                .spawn(async move {
                    // GPUI Kit measures an empty indent when first wrapping the
                    // source textarea. Warm that font fallback during startup.
                    gpui::WindowTextSystem::new(text_system).layout_line("", px(14.), &[], None);
                })
                .detach();
            Popup::bind_keys(cx);
            settings::bind_keys(cx);
            let settings = cx.new(AppSettings::load);
            cx.background_executor()
                .spawn(async move {
                    if let Err(error) = desktop::tray::run(sender).await {
                        eprintln!("Could not start the Altumflow tray icon. {error:#}");
                    }
                })
                .detach();
            let auto_dismiss =
                env::var_os("ALTUMFLOW_KEEP_POPUP_OPEN").as_deref() != Some("1".as_ref());
            cx.spawn(async move |cx| {
                let _instance = instance;
                let dimensions = Rc::new(Cell::new(size(px(520.), px(508.))));
                let (config, provider_ids) = cx.update(|cx| {
                    let settings = settings.read(cx);
                    (settings.config(), settings.provider_ids())
                });
                let preferences =
                    Rc::new(RefCell::new(PopupPreferences::load(&config, &provider_ids)));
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
                        Command::OpenSettings => {
                            cx.update(|cx| AppSettings::open(settings.clone(), cx))
                                .await;
                            continue;
                        }
                        Command::Quit => {
                            cx.background_executor()
                                .spawn(async { desktop::cleanup_popup() })
                                .await;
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
                        if (focused || preferences.borrow().pinned)
                            && handle
                                .update(cx, |_, window, cx| {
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
                    let pinned = preferences.borrow().pinned;
                    if let Err(error) = cx
                        .background_executor()
                        .spawn(async move { desktop::prepare_popup(auto_dismiss, pinned) })
                        .await
                    {
                        eprintln!("Could not prepare the translation popup. {error}");
                    }
                    match cx
                        .update(|cx| {
                            Popup::open(
                                source,
                                dimensions.clone(),
                                preferences.clone(),
                                settings.clone(),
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
