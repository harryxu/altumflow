mod instance;
mod selection;
mod tray;
mod worker;

use std::{env, thread, time::Instant};

use altumflow_ipc::{DEFAULT_UI_IDLE_SECS, DaemonToUi};
use anyhow::{Context as _, Result, bail};
use futures_lite::future::block_on;
use instance::{Command, Instance};
use selection::Selection;
use worker::{WorkerEvent, WorkerManager};

enum DaemonEvent {
    Command(Command),
    Worker(WorkerEvent),
}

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

    let (cmd_tx, cmd_rx) = async_channel::bounded(16);
    let (worker_tx, worker_rx) = async_channel::bounded(32);
    let (event_tx, event_rx) = async_channel::bounded(48);

    instance.listen(cmd_tx.clone())?;
    if let Some(command) = command {
        cmd_tx.try_send(command)?;
    }
    if env::var_os("ALTUMFLOW_NO_PORTAL").is_none() {
        instance::register_shortcut(cmd_tx.clone());
    }

    let tray_cmd_tx = cmd_tx.clone();
    thread::Builder::new()
        .name("altumflow-tray".into())
        .spawn(move || {
            if let Err(error) = block_on(tray::run(tray_cmd_tx)) {
                eprintln!("Could not start the Altumflow tray icon. {error:#}");
            }
        })?;

    let cmd_forward_tx = event_tx.clone();
    thread::Builder::new()
        .name("altumflow-cmd-bridge".into())
        .spawn(move || {
            while let Ok(command) = cmd_rx.recv_blocking() {
                if cmd_forward_tx
                    .send_blocking(DaemonEvent::Command(command))
                    .is_err()
                {
                    break;
                }
            }
        })?;

    let worker_forward_tx = event_tx.clone();
    thread::Builder::new()
        .name("altumflow-worker-bridge".into())
        .spawn(move || {
            while let Ok(event) = worker_rx.recv_blocking() {
                if worker_forward_tx
                    .send_blocking(DaemonEvent::Worker(event))
                    .is_err()
                {
                    break;
                }
            }
        })?;

    let auto_dismiss = env::var_os("ALTUMFLOW_KEEP_POPUP_OPEN").as_deref() != Some("1".as_ref());
    let idle_timeout_secs = env::var("ALTUMFLOW_UI_IDLE_SECS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(DEFAULT_UI_IDLE_SECS);

    let mut workers = WorkerManager::new(
        instance.runtime_dir().to_path_buf(),
        auto_dismiss,
        idle_timeout_secs,
        worker_tx,
    );
    let mut selection = Selection::default();

    while let Ok(event) = event_rx.recv_blocking() {
        match event {
            DaemonEvent::Worker(worker_event) => {
                workers.handle_event(worker_event);
            }
            DaemonEvent::Command(command) => {
                let started = Instant::now();
                if env::var_os("ALTUMFLOW_TRACE").is_some() {
                    eprintln!("trigger received");
                }
                match command {
                    Command::Translate => {
                        let elapsed_ms = started.elapsed().as_millis() as u64;
                        if let Err(error) = workers.send_command(|seq| DaemonToUi::Translate {
                            seq,
                            source: Ok(None),
                            elapsed_ms,
                        }) {
                            eprintln!("Could not open the translation popup. {error:#}");
                        }
                    }
                    Command::TranslateSelection => {
                        let source = selection.capture().map_err(|error| error.to_string());
                        let elapsed_ms = started.elapsed().as_millis() as u64;
                        if let Err(error) = workers.send_command(|seq| DaemonToUi::Translate {
                            seq,
                            source,
                            elapsed_ms,
                        }) {
                            eprintln!("Could not open the translation popup. {error:#}");
                        }
                    }
                    Command::OpenSettings => {
                        if let Err(error) =
                            workers.send_command(|seq| DaemonToUi::OpenSettings { seq })
                        {
                            eprintln!("Could not open Altumflow Settings. {error:#}");
                        }
                    }
                    Command::Quit => {
                        workers.shutdown();
                        instance::cleanup_popup(std::process::id());
                        break;
                    }
                }
            }
        }
    }

    drop(cmd_tx);
    drop(instance);
    Ok(())
}
