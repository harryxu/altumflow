mod desktop;
mod popup;
mod settings;
mod source_input;
mod translation;

use std::{cell::Cell, env, rc::Rc, time::Instant};

use anyhow::{Context as _, Result, bail};
use desktop::{Command, Instance};
use gpui::{AppContext as _, QuitMode, SharedString, WindowHandle, px, size};
use popup::{Popup, PopupPreferences};
use settings::ProviderSettings;

fn main() -> Result<()> {
    let mut arguments = env::args().skip(1);
    let argument = arguments.next();
    let command = match argument.as_deref() {
        None | Some("serve") => None,
        Some("translate") => Some(Command::Activate),
        Some("quit") => Some(Command::Quit),
        Some("--help" | "-h") => {
            println!(
                "Altumflow\n\nUsage: altumflow [serve | translate | quit]"
            );
            return Ok(());
        }
        Some(argument) => bail!("Unknown argument {argument}. Run altumflow --help."),
    };
    if arguments.next().is_some() {
        bail!("Altumflow accepts one command. Run altumflow --help.");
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
        desktop::register_shortcut(sender);
    }

    gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            if env::var_os("ALTUMFLOW_TRACE").is_some() {
                eprintln!("compositor={}", cx.compositor_name());
            }
            Popup::bind_keys(cx);
            settings::bind_keys(cx);
            let settings = cx.new(ProviderSettings::load);
            let auto_dismiss =
                env::var_os("ALTUMFLOW_KEEP_POPUP_OPEN").as_deref() != Some("1".as_ref());
            let is_hyprland = desktop::is_hyprland();
            cx.spawn(async move |cx| {
                let _instance = instance;
                let dimensions = Rc::new(Cell::new(size(px(520.), px(508.))));
                let preferences = Rc::new(Cell::new(PopupPreferences::default()));
                let mut popup: Option<WindowHandle<Popup>> = None;
                while let Ok(command) = receiver.recv().await {
                    let started = Instant::now();
                    if env::var_os("ALTUMFLOW_TRACE").is_some() {
                        eprintln!("trigger received");
                    }
                    let source = match command {
                        Command::Activate => cx
                            .background_executor()
                            .spawn(async { desktop::read_selection() })
                            .await
                            .map_err(|error| SharedString::from(error.to_string())),
                        Command::Quit => {
                            cx.update(|cx| cx.quit());
                            break;
                        }
                    };

                    if let Some(handle) = popup
                        && let Ok(active) =
                            handle.update(cx, |_, window, _| window.is_window_active())
                    {
                        let focused = active
                            || cx
                                .background_executor()
                                .spawn(async { desktop::focus_popup() })
                                .await;
                        if focused
                            && handle
                                .update(cx, |popup, window, cx| {
                                    popup.replace(source.clone(), started, window, cx)
                                })
                                .is_ok()
                        {
                            continue;
                        }
                        // Wayland compositors can decline to focus an existing window.
                        // Reopen on the active desktop when focusing it did not work.
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                    if let Err(error) = cx
                        .background_executor()
                        .spawn(async move { desktop::prepare_popup(auto_dismiss) })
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
                                auto_dismiss && !is_hyprland,
                                cx,
                            )
                        })
                        .await
                    {
                        Ok(window) => popup = Some(window),
                        Err(error) => eprintln!("Could not open the translation popup. {error}"),
                    }
                }
            })
            .detach();
        });

    Ok(())
}
