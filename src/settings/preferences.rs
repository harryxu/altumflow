use serde_json::{Value, json};

use crate::translation::{ProviderId, TranslationProvider};
pub(crate) use altumflow::ConfigFile;

pub(crate) struct ProviderToggle {
    provider_id: ProviderId,
    enabled: bool,
    preferences: ConfigFile,
    save_failed: bool,
}

impl ProviderToggle {
    pub(crate) fn load(provider: &dyn TranslationProvider, preferences: ConfigFile) -> Self {
        let enabled = preferences.load()["translators"][provider.id().as_str()]["enabled"]
            .as_bool()
            .unwrap_or(provider.default_enabled());
        Self {
            provider_id: provider.id(),
            enabled,
            preferences,
            save_failed: false,
        }
    }

    pub(crate) fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub(crate) fn save_failed(&self) -> bool {
        self.save_failed
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.save_fields(enabled, json!({ "enabled": enabled }));
    }

    pub(crate) fn save_fields(&mut self, enabled: bool, values: Value) {
        self.enabled = enabled;
        self.save_failed = self
            .preferences
            .save_section(&["translators", self.provider_id.as_str()], values)
            .is_err();
    }
}
