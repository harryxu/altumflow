extern crate gpui_kit as gpui;

mod desktop;
mod popup;
mod settings;
mod translation;
mod ui;

use std::{
    cell::RefCell,
    env,
    io::{BufReader, BufWriter},
    os::unix::net::UnixStream,
    path::PathBuf,
    rc::Rc,
    thread,
    time::{Duration, Instant},
};

use altumflow_ipc::{DaemonToUi, UiToDaemon, read_message, write_message};
use anyhow::{Context as _, Result, bail};
use gpui::{AnyWindowHandle, AppContext as _, QuitMode, SharedString, WeakEntity, px};
use popup::{Popup, PopupSession};
use settings::AppSettings;

#[derive(Default)]
struct WorkerState {
    popup_opening: bool,
    last_handled_seq: u64,
}

fn parse_socket_arg() -> Result<PathBuf> {
    let mut arguments = env::args().skip(1);
    match (arguments.next().as_deref(), arguments.next(), arguments.next()) {
        (Some("--socket"), Some(path), None) => Ok(PathBuf::from(path)),
        _ => bail!(
            "altumflow-ui is an internal UI worker started by `altumflow`.\n\
             Usage: altumflow-ui --socket <path>"
        ),
    }
}

fn main() -> Result<()> {
    let socket_path = parse_socket_arg()?;
    let stream = UnixStream::connect(&socket_path)
        .with_context(|| format!("Could not connect to daemon socket {}", socket_path.display()))?;
    let write_stream = stream.try_clone()?;
    let mut reader = BufReader::new(stream);

    let (session_owner_pid, auto_dismiss, idle_timeout_secs, initial_session) =
        match read_message::<DaemonToUi>(&mut reader)? {
            Some(DaemonToUi::Init {
                session_owner_pid,
                auto_dismiss,
                idle_timeout_secs,
                session,
            }) => (session_owner_pid, auto_dismiss, idle_timeout_secs, session),
            Some(DaemonToUi::Quit) | None => return Ok(()),
            Some(other) => bail!("Unexpected initial daemon message: {other:?}"),
        };

    let (cmd_tx, cmd_rx) = async_channel::bounded::<DaemonToUi>(32);
    let (out_tx, out_rx) = async_channel::bounded::<UiToDaemon>(32);

    thread::Builder::new()
        .name("altumflow-ui-ipc-read".into())
        .spawn(move || {
            while let Ok(Some(message)) = read_message::<DaemonToUi>(&mut reader) {
                if cmd_tx.send_blocking(message).is_err() {
                    break;
                }
            }
        })?;

    thread::Builder::new()
        .name("altumflow-ui-ipc-write".into())
        .spawn(move || {
            let mut writer = BufWriter::new(write_stream);
            while let Ok(message) = out_rx.recv_blocking() {
                if write_message(&mut writer, &message).is_err() {
                    break;
                }
            }
        })?;

    let (session_tx, session_rx) = async_channel::bounded(16);
    let session_out_tx = out_tx.clone();
    thread::Builder::new()
        .name("altumflow-ui-session-sync".into())
        .spawn(move || {
            while let Ok(session) = session_rx.recv_blocking() {
                if session_out_tx
                    .send_blocking(UiToDaemon::SessionUpdated(session))
                    .is_err()
                {
                    break;
                }
            }
        })?;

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
            let popup_host = desktop::system_popup_host(session_owner_pid);
            let worker_state = Rc::new(RefCell::new(WorkerState::default()));

            let _ = out_tx.try_send(UiToDaemon::Ready);

            // Command dispatch loop driven by the daemon.
            let command_settings = settings.clone();
            let command_state = worker_state.clone();
            cx.spawn(async move |cx| {
                let session = Rc::new(RefCell::new(PopupSession::from_ipc(
                    &initial_session,
                    session_tx,
                )));
                let mut popup: Option<(AnyWindowHandle, WeakEntity<Popup>)> = None;

                while let Ok(message) = cmd_rx.recv().await {
                    match message {
                        DaemonToUi::Init { .. } => {}
                        DaemonToUi::Quit => {
                            cx.update(|cx| cx.quit());
                            return;
                        }
                        DaemonToUi::OpenSettings { seq } => {
                            cx.update(|cx| AppSettings::open(command_settings.clone(), cx))
                                .await;
                            command_state.borrow_mut().last_handled_seq = seq;
                        }
                        DaemonToUi::Translate {
                            seq,
                            source,
                            elapsed_ms,
                        } => {
                            command_state.borrow_mut().popup_opening = true;
                            let started = Instant::now()
                                .checked_sub(Duration::from_millis(elapsed_ms))
                                .unwrap_or_else(Instant::now);
                            let source = source.map_err(SharedString::from);

                            let mut reused = false;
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
                                let pinned =
                                    cx.update(|cx| command_settings.read(cx).popup_pinned());
                                if (focused || pinned)
                                    && handle
                                        .update(cx, |_, window, cx| {
                                            view.update(cx, |popup, cx| {
                                                popup.replace(source.clone(), started, window, cx)
                                            });
                                        })
                                        .is_ok()
                                {
                                    reused = true;
                                } else {
                                    // Wayland compositors can decline to focus an existing window.
                                    // Reopen on the active desktop when focusing it did not work.
                                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                                }
                            }

                            if !reused {
                                let pinned =
                                    cx.update(|cx| command_settings.read(cx).popup_pinned());
                                if let Err(error) = cx
                                    .background_executor()
                                    .spawn(async move {
                                        desktop::prepare_popup(
                                            session_owner_pid,
                                            auto_dismiss,
                                            pinned,
                                        )
                                    })
                                    .await
                                {
                                    eprintln!("Could not prepare the translation popup. {error}");
                                }
                                match cx
                                    .update(|cx| {
                                        Popup::open(
                                            source,
                                            session.clone(),
                                            command_settings.clone(),
                                            popup_host.clone(),
                                            started,
                                            auto_dismiss,
                                            cx,
                                        )
                                    })
                                    .await
                                {
                                    Ok((window, view)) => {
                                        popup = Some((window, view.downgrade()));
                                    }
                                    Err(error) => {
                                        eprintln!("Could not open the translation popup. {error}");
                                    }
                                }
                            }

                            let mut state = command_state.borrow_mut();
                            state.popup_opening = false;
                            state.last_handled_seq = seq;
                        }
                    }
                }
                // Daemon disconnected: exit cleanly so we never orphan the UI worker.
                cx.update(|cx| cx.quit());
            })
            .detach();

            // Idle monitor: request graceful exit once all windows and background
            // downloads have been inactive for `idle_timeout_secs`.
            let idle_ttl = Duration::from_secs(idle_timeout_secs);
            let check_interval = if idle_ttl.is_zero() {
                Duration::from_millis(50)
            } else {
                Duration::from_millis(500)
            };
            cx.spawn(async move |cx| {
                let mut idle_since: Option<Instant> = None;
                let mut requested_seq: Option<u64> = None;
                loop {
                    cx.background_executor().timer(check_interval).await;
                    let (busy, last_seq) = cx.update(|cx| {
                        let state = worker_state.borrow();
                        let busy = !cx.windows().is_empty()
                            || state.popup_opening
                            || settings.read(cx).window_is_open()
                            || settings.read(cx).has_background_work(cx);
                        (busy, state.last_handled_seq)
                    });
                    if busy || last_seq == 0 {
                        idle_since = None;
                        requested_seq = None;
                        continue;
                    }
                    let since = *idle_since.get_or_insert_with(Instant::now);
                    if since.elapsed() >= idle_ttl && requested_seq != Some(last_seq) {
                        requested_seq = Some(last_seq);
                        if out_tx
                            .try_send(UiToDaemon::IdleShutdownRequest { last_seq })
                            .is_err()
                        {
                            break;
                        }
                    }
                }
            })
            .detach();
        });

    Ok(())
}
