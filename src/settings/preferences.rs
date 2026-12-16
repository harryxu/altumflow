use std::{
    env, fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use serde_json::{Map, Value, json};

use crate::translation::{ProviderId, TranslationProvider};

#[derive(Clone, Default)]
pub(crate) struct ConfigFile(Option<PathBuf>);

impl ConfigFile {
    pub(crate) fn new() -> Self {
        Self(
            env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
                .map(|path| path.join("altumflow")),
        )
    }

    #[cfg(test)]
    pub(crate) fn with_directory(directory: PathBuf) -> Self {
        Self(Some(directory))
    }

    pub(super) fn directory(&self) -> Option<&Path> {
        self.0.as_deref()
    }

    pub(crate) fn load(&self) -> Value {
        let Some(directory) = self.directory() else {
            return Value::Null;
        };
        match read_config(directory) {
            Ok(config) => config,
            Err(error) => {
                eprintln!("Could not read config.yml: {error}");
                Value::Null
            }
        }
    }

    pub(crate) fn save_section(&self, section: &[&str], values: Value) -> io::Result<()> {
        let directory = self.directory().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "Could not find the configuration directory",
            )
        })?;
        fs::create_dir_all(directory)?;
        let lock = fs::File::open(directory)?;
        lock.lock()?;
        let mut config = read_config(directory)?;

        let mut group = &mut config;
        for name in section {
            group = object(group)?.entry(*name).or_insert_with(|| json!({}));
        }
        object(group)?.extend(
            values
                .as_object()
                .expect("configuration fields form a mapping")
                .clone(),
        );
        write_config(directory, &config)
    }
}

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

fn object(value: &mut Value) -> io::Result<&mut Map<String, Value>> {
    value.as_object_mut().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Expected a configuration mapping",
        )
    })
}

fn read_config(directory: &Path) -> io::Result<Value> {
    let yaml = match fs::read(directory.join("config.yml")) {
        Ok(yaml) => yaml,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(json!({})),
        Err(error) => return Err(error),
    };
    let mut config: Value = serde_saphyr::from_slice(&yaml).map_err(io::Error::other)?;
    if config.is_null() {
        config = json!({});
    }
    object(&mut config)?;
    Ok(config)
}

fn write_config(directory: &Path, config: &Value) -> io::Result<()> {
    let yaml = serde_saphyr::to_string(config).map_err(io::Error::other)?;
    let pending = directory.join(format!(".config.yml.{}.tmp", std::process::id()));
    let result = (|| {
        let mut file = fs::File::create(&pending)?;
        file.write_all(yaml.as_bytes())?;
        file.sync_all()?;
        fs::rename(&pending, directory.join("config.yml"))
    })();
    if result.is_err() {
        let _ = fs::remove_file(pending);
    }
    result
}
