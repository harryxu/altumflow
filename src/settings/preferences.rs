use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use serde_json::Value;

pub(super) struct PreferenceFile(Option<PathBuf>);

impl PreferenceFile {
    pub(super) fn new(name: &str) -> Self {
        Self(
            env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
                .map(|path| path.join("altumflow").join(name)),
        )
    }

    pub(super) fn load(&self) -> Option<Value> {
        let contents = fs::read(self.0.as_ref()?).ok()?;
        serde_json::from_slice(&contents).ok()
    }

    pub(super) fn directory(&self) -> Option<&Path> {
        self.0.as_deref()?.parent()
    }

    pub(super) fn save(&self, value: &Value) -> io::Result<()> {
        let path = self.0.as_ref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "Could not find the configuration directory",
            )
        })?;
        let directory = path.parent().expect("settings have a config directory");
        fs::create_dir_all(directory)?;
        let mut pending = path.as_os_str().to_os_string();
        pending.push(format!(".{}.tmp", std::process::id()));
        let result =
            fs::write(&pending, value.to_string()).and_then(|()| fs::rename(&pending, path));
        if result.is_err() {
            let _ = fs::remove_file(pending);
        }
        result
    }
}
