use std::sync::Arc;

use gpui::{Context, EventEmitter};

use crate::translation::{
    TranslationBackend,
    google::{FreeGoogleBackend, GoogleBackend},
};

use super::preferences::PreferenceFile;

mod panel;
pub(super) use panel::{GooglePanel, bind_keys};

const GOOGLE_CREDENTIAL: &str = "io.github.harryxu.Altumflow/google-cloud-translation";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Cloud,
    Free,
}

impl Mode {
    const ALL: [Self; 2] = [Self::Cloud, Self::Free];

    fn label(self) -> &'static str {
        match self {
            Self::Cloud => "Google Cloud Translation API",
            Self::Free => "Free Google Translate API",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Cloud => "cloud",
            Self::Free => "free",
        }
    }
}

pub(super) struct GoogleSettingsChanged;

impl EventEmitter<GoogleSettingsChanged> for GoogleSettings {}

pub(super) struct GoogleSettings {
    enabled: bool,
    mode: Mode,
    preferences: PreferenceFile,
    preferences_save_failed: bool,
    google: Option<Arc<GoogleBackend>>,
    key_is_persistent: bool,
    cloud_credentials_loaded: bool,
    busy: bool,
    status: Option<&'static str>,
}

impl GoogleSettings {
    pub(super) fn load(cx: &mut Context<Self>) -> Self {
        let preferences = PreferenceFile::new("google.json");
        let saved = preferences.load().unwrap_or_default();
        let enabled = saved["enabled"].as_bool().unwrap_or(true);
        let mode = if saved["mode"].as_str() == Some(Mode::Free.key()) {
            Mode::Free
        } else {
            Mode::Cloud
        };
        let mut settings = Self {
            enabled,
            mode,
            preferences,
            preferences_save_failed: false,
            google: None,
            key_is_persistent: false,
            cloud_credentials_loaded: false,
            busy: false,
            status: None,
        };
        if mode == Mode::Cloud {
            settings.load_cloud_credentials(cx);
        }
        settings
    }

    fn load_cloud_credentials(&mut self, cx: &mut Context<Self>) {
        if self.cloud_credentials_loaded {
            return;
        }
        self.cloud_credentials_loaded = true;
        self.busy = true;
        let read = cx.read_credentials(GOOGLE_CREDENTIAL);
        cx.spawn(async move |settings, cx| {
            let backend = read
                .await
                .ok()
                .flatten()
                .and_then(|(_, password)| String::from_utf8(password).ok())
                .and_then(GoogleBackend::new)
                .map(Arc::new);
            let _ = settings.update(cx, |settings, cx| {
                settings.key_is_persistent = backend.is_some();
                settings.replace_google(backend, cx);
                settings.busy = false;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn backend(&self) -> Option<Arc<dyn TranslationBackend>> {
        if !self.enabled {
            return None;
        }
        match self.mode {
            Mode::Cloud => self
                .google
                .clone()
                .map(|backend| backend as Arc<dyn TranslationBackend>),
            Mode::Free => Some(Arc::new(FreeGoogleBackend::new())),
        }
    }

    fn set_preferences(&mut self, enabled: bool, mode: Mode, cx: &mut Context<Self>) {
        if self.enabled == enabled && self.mode == mode && !self.preferences_save_failed {
            return;
        }
        let previous = self.enabled.then_some(self.mode);
        self.enabled = enabled;
        self.mode = mode;
        if mode == Mode::Cloud {
            self.load_cloud_credentials(cx);
        }
        self.preferences_save_failed = self
            .preferences
            .save(&serde_json::json!({
                "enabled": self.enabled,
                "mode": self.mode.key(),
            }))
            .is_err();
        if previous != self.enabled.then_some(self.mode) {
            cx.emit(GoogleSettingsChanged);
        }
        cx.notify();
    }

    fn replace_google(&mut self, backend: Option<Arc<GoogleBackend>>, cx: &mut Context<Self>) {
        if self.google != backend {
            self.google = backend;
            if self.enabled && self.mode == Mode::Cloud {
                cx.emit(GoogleSettingsChanged);
            }
        }
    }

    fn save(&mut self, key: String, cx: &mut Context<Self>) -> bool {
        if self.busy {
            return false;
        }
        let Some(backend) = GoogleBackend::new(key).map(Arc::new) else {
            self.status = Some("Enter a valid Google Cloud API key.");
            cx.notify();
            return false;
        };
        self.busy = true;
        self.status = None;
        let write = cx.write_credentials(GOOGLE_CREDENTIAL, "google-cloud", backend.api_key());
        cx.spawn(async move |settings, cx| {
            let stored = write.await.is_ok();
            let _ = settings.update(cx, |settings, cx| {
                settings.replace_google(Some(backend), cx);
                settings.key_is_persistent |= stored;
                settings.busy = false;
                settings.status = Some(if stored {
                    "API key saved."
                } else {
                    "Keyring unavailable. This key is active for this session."
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
        true
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.google.is_none() {
            return;
        }
        if !self.key_is_persistent {
            self.replace_google(None, cx);
            self.status = Some("API key removed.");
            cx.notify();
            return;
        }
        self.busy = true;
        let delete = cx.delete_credentials(GOOGLE_CREDENTIAL);
        cx.spawn(async move |settings, cx| {
            let removed = delete.await.is_ok();
            let _ = settings.update(cx, |settings, cx| {
                if removed {
                    settings.replace_google(None, cx);
                    settings.key_is_persistent = false;
                }
                settings.busy = false;
                settings.status = Some(if removed {
                    "API key removed."
                } else {
                    "Could not remove the API key from the keyring."
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
