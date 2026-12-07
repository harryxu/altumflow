mod desktop;
mod popup;
mod translation;

use std::{cell::Cell, env, rc::Rc, time::Instant};

use anyhow::{Context as _, Result, bail};
use desktop::{Command, Instance};
use gpui::{QuitMode, SharedString, WindowHandle, px, size};
use popup::Popup;

fn main() -> Result<()> {
    let mut arguments = env::args().skip(1);
    let argument = arguments.next();
    let command = match argument.as_deref() {
        None | Some("serve") => None,
        Some("translate") => Some(Command::Activate),
        Some("demo") => Some(Command::Demo),
        Some("quit") => Some(Command::Quit),
        Some("--help" | "-h") => {
            println!(
                "Altumflow desktop prototype\n\nUsage: altumflow [serve | translate | demo | quit]"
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
            cx.spawn(async move |cx| {
                let _instance = instance;
                let dimensions = Rc::new(Cell::new(size(px(520.), px(380.))));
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
                        Command::Demo => {
                            Ok(Some("The window follows the active screen.".to_owned()))
                        }
                        Command::Quit => {
                            cx.update(|cx| cx.quit());
                            break;
                        }
                    };

                    if let Some(window) = popup
                        && window
                            .update(cx, |popup, window, cx| {
                                popup.replace(source.clone(), started, cx);
                                window.activate_window();
                            })
                            .is_ok()
                    {
                        continue;
                    }
                    if let Err(error) = cx
                        .background_executor()
                        .spawn(async { desktop::prepare_popup() })
                        .await
                    {
                        eprintln!("Could not prepare the translation popup. {error}");
                    }
                    match cx
                        .update(|cx| Popup::open(source, dimensions.clone(), started, cx))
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
