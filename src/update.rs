mod install;
mod release;

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use altumflow::ConfigFile;
use gpui::{App, Context, Entity, prelude::*};
use serde_json::json;

use crate::desktop;
use release::Release;

pub enum State {
    Idle,
    Checking,
    Current,
    Available(Release),
    Downloading {
        bytes: u64,
        total: u64,
        cancel: Arc<AtomicBool>,
    },
    Ready(Release, PathBuf),
    Installing,
}

pub struct Updates {
    config: ConfigFile,
    pub state: State,
    pub automatic: bool,
    pub error: Option<String>,
    last_check: u64,
    skipped: Option<String>,
    manual: bool,
    #[cfg(target_os = "linux")]
    quit: Option<async_channel::Sender<desktop::Command>>,
    #[cfg(target_os = "linux")]
    pub restart: Option<install::Replacement>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Updates {
    pub fn new(config: ConfigFile, saved: &serde_json::Value) -> Self {
        let prefs = &saved["updates"];
        Self {
            automatic: prefs["automatic"]
                .as_bool()
                .unwrap_or(!cfg!(debug_assertions) && release::public_key().is_some()),
            last_check: prefs["last_check"].as_u64().unwrap_or_default(),
            skipped: prefs["skipped"].as_str().map(str::to_owned),
            config,
            state: State::Idle,
            error: None,
            manual: false,
            #[cfg(target_os = "linux")]
            quit: None,
            #[cfg(target_os = "linux")]
            restart: None,
        }
    }

    pub fn start(
        entity: Entity<Self>,
        _commands: async_channel::Sender<desktop::Command>,
        cx: &mut App,
    ) {
        #[cfg(target_os = "linux")]
        entity.update(cx, |updates, _| updates.quit = Some(_commands));
        cx.spawn(async move |cx| {
            let mut delay = 30;
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(delay))
                    .await;
                entity.update(cx, |updates, cx| {
                    if updates.due(now()) {
                        updates.check(false, cx);
                    }
                });
                delay = 3600;
            }
        })
        .detach();
    }

    fn due(&self, now: u64) -> bool {
        self.automatic && (now < self.last_check || now - self.last_check >= 86400)
    }

    fn should_show(&self, release: &Release) -> bool {
        self.manual
            || (self.automatic && self.skipped.as_ref() != Some(&release.version.to_string()))
    }

    pub fn available(&self) -> bool {
        matches!(
            self.state,
            State::Available(_) | State::Downloading { .. } | State::Ready(..) | State::Installing
        )
    }

    fn save(&mut self, values: serde_json::Value) {
        if let Err(e) = self.config.save_section(&["updates"], values) {
            self.error = Some(format!("Could not save update preferences. {e}"));
        }
    }

    pub fn set_automatic(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.automatic = enabled;
        self.save(json!({"automatic": enabled}));
        cx.notify();
    }

    pub fn skip(&mut self, cx: &mut Context<Self>) {
        if let State::Available(release) = &self.state {
            self.skipped = Some(release.version.to_string());
            self.save(json!({"skipped": self.skipped}));
            self.state = State::Idle;
            desktop::set_update_available(false);
            cx.notify();
        }
    }

    pub fn check(&mut self, manual: bool, cx: &mut Context<Self>) {
        if matches!(self.state, State::Checking) {
            self.manual |= manual;
            return;
        }
        if !matches!(
            self.state,
            State::Idle | State::Current | State::Available(_) | State::Ready(..)
        ) {
            return;
        }
        self.manual = manual;
        self.error = None;
        let previous = std::mem::replace(&mut self.state, State::Checking);
        cx.notify();
        cx.spawn(async move |updates, cx| {
            let result = cx.background_spawn(async { release::check() }).await;
            let _ = updates.update(cx, |updates, cx| {
                updates.state = match result {
                    Ok(release) => {
                        updates.last_check = now();
                        updates.save(json!({"last_check": updates.last_check}));
                        match release {
                            Some(release) if !updates.should_show(&release) => State::Idle,
                            Some(release) => match previous {
                                State::Ready(old, path)
                                    if old.version == release.version && path.is_file() =>
                                {
                                    State::Ready(release, path)
                                }
                                _ => State::Available(release),
                            },
                            None => State::Current,
                        }
                    }
                    Err(error) => {
                        if updates.manual {
                            updates.error = Some(format!("Could not check for updates. {error}"));
                        }
                        previous
                    }
                };
                desktop::set_update_available(updates.available());
                cx.notify();
            });
        })
        .detach();
    }

    pub fn download(&mut self, cx: &mut Context<Self>) {
        let State::Available(release) = &self.state else {
            return;
        };
        let Some(package) = &release.package else {
            return;
        };
        let release = release.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        self.error = None;
        self.state = State::Downloading {
            bytes: 0,
            total: package.size,
            cancel: cancel.clone(),
        };
        cx.notify();
        let (tx, rx) = async_channel::bounded(1);
        let task = cx.background_spawn(async move {
            let result = release.download(&cancel, |bytes| {
                let _ = tx.try_send(bytes);
            });
            (release, result, cancel.load(Ordering::Relaxed))
        });
        cx.spawn(async move |updates, cx| {
            while let Ok(count) = rx.recv().await {
                let _ = updates.update(cx, |updates, cx| {
                    if let State::Downloading { bytes, .. } = &mut updates.state {
                        *bytes = count;
                        cx.notify();
                    }
                });
            }
            let (release, result, cancelled) = task.await;
            let _ = updates.update(cx, |updates, cx| {
                updates.state = match result {
                    Ok(path) => State::Ready(release, path),
                    Err(error) => {
                        if !cancelled {
                            updates.error = Some(format!("Download failed. {error}"));
                        }
                        State::Available(release)
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub fn install(&mut self, cx: &mut Context<Self>) {
        let State::Ready(release, path) = &self.state else {
            return;
        };
        let Some(package) = release.package.clone() else {
            return;
        };
        let (release, path) = (release.clone(), path.clone());
        self.error = None;
        self.state = State::Installing;
        cx.notify();
        cx.spawn(async move |updates, cx| {
            let (path, result) = cx
                .background_spawn(async move {
                    #[cfg(target_os = "macos")]
                    let result = install::open_image(&package, &path);
                    #[cfg(target_os = "linux")]
                    let result = install::appimage()
                        .ok_or_else(|| anyhow::anyhow!("AppImage location unavailable."))
                        .and_then(|target| install::replace(&package, &path, target));
                    (path, result)
                })
                .await;
            let _ = updates.update(cx, |updates, cx| {
                match result {
                    #[cfg(target_os = "linux")]
                    Ok(replacement) => {
                        updates.restart = Some(replacement);
                        let sender = updates.quit.clone().expect("Resident command channel");
                        cx.spawn(async move |_, _| {
                            let _ = sender.send(desktop::Command::Quit).await;
                        })
                        .detach();
                        return;
                    }
                    #[cfg(target_os = "macos")]
                    Ok(()) => {}
                    Err(error) => {
                        updates.error = Some(format!("Could not apply the update. {error}"))
                    }
                }
                updates.state = if !path.is_file() {
                    State::Available(release)
                } else {
                    State::Ready(release, path)
                };
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(target_os = "linux")]
pub use install::appimage;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_respects_preferences_and_clock_changes() {
        let mut model = Updates::new(
            ConfigFile::default(),
            &json!({"updates": {"automatic":true, "last_check":100000}}),
        );
        assert!(!model.due(186399));
        assert!(model.due(186400));
        assert!(model.due(99999));
        model.automatic = false;
        assert!(!model.due(186400));
    }

    #[gpui::test]
    async fn about_controls_persist_preferences_and_cancel_downloads(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::test::TestWindowExt;
        let dir = tempfile::tempdir().unwrap();
        let config = ConfigFile::with_directory(dir.path().to_owned());
        let (handle, view, settings) = crate::settings::tests::open_settings(cx).await;
        let entity = cx.update(|cx| settings.read(cx).updates.clone());
        let cancel = Arc::new(AtomicBool::new(false));
        entity.update(cx, |updates, cx| {
            updates.config = config.clone();
            updates.automatic = false;
            updates.state = State::Downloading {
                bytes: 7,
                total: 10,
                cancel: cancel.clone(),
            };
            cx.notify();
        });
        crate::settings::tests::type_search(handle, &view, "automatically check", cx);
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.find("update-progress");
            window.click("cancel-update", cx);
            window.click("auto-update-check", cx);
        })
        .unwrap();
        assert!(cancel.load(Ordering::Relaxed));
        assert_eq!(config.load()["updates"]["automatic"], true);
        entity.update(cx, |updates, cx| {
            updates.state = State::Available(Release {
                version: "1.2.3".parse().unwrap(),
                package: None,
            });
            cx.notify();
        });
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("download-update").is_none());
            window.click("release-notes", cx);
            window.click("skip-update", cx);
        })
        .unwrap();
        assert_eq!(
            cx.opened_url().as_deref(),
            Some("https://github.com/harryxu/altumflow/releases/tag/v1.2.3")
        );
        assert_eq!(config.load()["updates"]["skipped"], "1.2.3");
        assert!(!entity.read_with(cx, |updates, _| updates.available()));
    }
}
