use std::{
    env, fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use serde_json::{Map, Value, json};

/// The shared config.yml location. Use `new()` for the user's configuration.
/// The default has no backing directory and never writes to disk.
#[derive(Clone, Default)]
pub struct ConfigFile(Option<PathBuf>);

impl ConfigFile {
    pub fn new() -> Self {
        Self(
            env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
                .map(|path| path.join("altumflow")),
        )
    }

    pub fn with_directory(directory: PathBuf) -> Self {
        Self(Some(directory))
    }

    pub fn directory(&self) -> Option<&Path> {
        self.0.as_deref()
    }

    pub fn load(&self) -> Value {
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

    pub fn save_section(&self, section: &[&str], values: Value) -> io::Result<()> {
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
