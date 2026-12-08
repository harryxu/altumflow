use std::{
    env, fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use serde_json::{Map, Value, json};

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

    pub(super) fn directory(&self) -> Option<&Path> {
        self.0.as_deref()
    }

    pub(crate) fn load(&self) -> Value {
        let Some(directory) = self.directory() else {
            return Value::Null;
        };
        match read_config(directory) {
            Ok(Some(config)) => config,
            Ok(None) => read_legacy(directory).0,
            Err(error) => {
                eprintln!("Could not read config.yml: {error}");
                Value::Null
            }
        }
    }

    pub(super) fn migrate(&self) -> io::Result<()> {
        let Some(directory) = self.directory().filter(|directory| directory.is_dir()) else {
            return Ok(());
        };
        let lock = fs::File::open(directory)?;
        lock.lock()?;
        if read_config(directory)?.is_none() {
            let (config, imported) = read_legacy(directory);
            if !imported.is_empty() || config != json!({}) {
                write_config(directory, &config)?;
                lock.sync_all()?;
                remove_imported_files(imported);
            }
        }
        Ok(())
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
        let (mut config, imported) = match read_config(directory)? {
            Some(config) => (config, Vec::new()),
            None => read_legacy(directory),
        };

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
        write_config(directory, &config)?;
        if !imported.is_empty() {
            lock.sync_all()?;
            remove_imported_files(imported);
        }
        Ok(())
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

fn read_config(directory: &Path) -> io::Result<Option<Value>> {
    let yaml = match fs::read(directory.join("config.yml")) {
        Ok(yaml) => yaml,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut config: Value = serde_saphyr::from_slice(&yaml).map_err(io::Error::other)?;
    if config.is_null() {
        config = json!({});
    }
    object(&mut config)?;
    Ok(Some(config))
}

fn read_legacy(directory: &Path) -> (Value, Vec<PathBuf>) {
    let mut config = json!({});
    let mut imported = Vec::new();
    for (name, section) in [
        ("appearance.json", &["appearance"][..]),
        ("google.json", &["translators", "google"][..]),
        ("bing.json", &["translators", "bing"][..]),
    ] {
        let path = directory.join(name);
        if let Some(value) = read_legacy_file(&path).filter(Value::is_object) {
            let mut group = &mut config;
            for key in section {
                group = &mut group[*key];
            }
            *group = value;
            imported.push(path);
        }
    }

    let path = directory.join("popup.json");
    if let Some(popup) = read_legacy_file(&path) {
        let mut migrated = json!({});
        for provider in ["google", "bing"] {
            if let Some(expanded) = popup["expanded"][provider].as_bool() {
                config["translators"][provider]["expanded"] = expanded.into();
                migrated["expanded"][provider] = expanded.into();
            }
        }
        if migrated == popup {
            imported.push(path);
        }
    }
    (config, imported)
}

fn read_legacy_file(path: &Path) -> Option<Value> {
    let contents = fs::read(path).ok()?;
    serde_json::from_slice(&contents).ok()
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

fn remove_imported_files(imported: Vec<PathBuf>) {
    for path in imported {
        if let Err(error) = fs::remove_file(&path) {
            eprintln!(
                "Could not remove the migrated file {}: {error}",
                path.display()
            );
        }
    }
}
