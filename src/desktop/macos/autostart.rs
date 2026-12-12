use std::{
    env, fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result};

use crate::desktop::{APP_ID, AutostartHost};

pub(super) fn system_autostart_host() -> Arc<dyn AutostartHost> {
    Arc::new(MacosAutostartHost::system())
}

struct MacosAutostartHost {
    plist_path: Option<PathBuf>,
    executable: Option<PathBuf>,
}

impl MacosAutostartHost {
    fn system() -> Self {
        let plist_path = env::var_os("HOME").map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("LaunchAgents")
                .join(format!("{APP_ID}.plist"))
        });
        let executable = env::current_exe().ok();
        Self {
            plist_path,
            executable,
        }
    }

    #[cfg(test)]
    fn with_paths(plist_path: PathBuf, executable: PathBuf) -> Self {
        Self {
            plist_path: Some(plist_path),
            executable: Some(executable),
        }
    }
}

impl AutostartHost for MacosAutostartHost {
    fn is_enabled(&self) -> bool {
        self.plist_path.as_deref().is_some_and(Path::is_file)
    }

    fn set_enabled(&self, enabled: bool) -> Result<()> {
        let plist_path = self
            .plist_path
            .as_deref()
            .context("Could not determine the macOS LaunchAgents directory")?;
        if enabled {
            let executable = self
                .executable
                .as_deref()
                .context("Could not determine the Altumflow executable path")?;
            let executable = executable
                .to_str()
                .context("The Altumflow executable path is not valid UTF-8")?;
            let parent = plist_path
                .parent()
                .context("LaunchAgent plist path has no parent directory")?;
            fs::create_dir_all(parent)?;
            let contents = launch_agent_plist(APP_ID, executable);
            write_atomic(plist_path, contents.as_bytes())?;
        } else {
            match fs::remove_file(plist_path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }
}

fn launch_agent_plist(label: &str, executable: &str) -> String {
    let label = escape_xml(label);
    let executable = escape_xml(executable);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{label}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{executable}</string>
        <string>serve</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>ProcessType</key>
    <string>Interactive</string>
</dict>
</plist>
"#
    )
}

fn escape_xml(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("launch-agent.plist");
    let pending = path.with_file_name(format!(".{file_name}.{}.tmp", std::process::id()));
    let result = (|| {
        let mut file = fs::File::create(&pending)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&pending, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(pending);
    }
    result
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use super::*;

    fn unique_test_dir(prefix: &str) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("altumflow-{prefix}-{}-{unique}", std::process::id()))
    }

    #[test]
    fn enables_writes_escaped_plist_and_disables_cleanly() {
        let dir = unique_test_dir("macos-autostart");
        let plist = dir.join(format!("{APP_ID}.plist"));
        let executable = PathBuf::from("/Applications/Altumflow & Friends.app/Contents/MacOS/altumflow");
        let host = MacosAutostartHost::with_paths(plist.clone(), executable);

        assert!(!host.is_enabled());

        host.set_enabled(true).unwrap();
        assert!(host.is_enabled());
        let contents = fs::read_to_string(&plist).unwrap();
        assert!(contents.contains("<string>io.github.harryxu.Altumflow</string>"));
        assert!(contents.contains(
            "<string>/Applications/Altumflow &amp; Friends.app/Contents/MacOS/altumflow</string>"
        ));
        assert!(contents.contains("<string>serve</string>"));
        assert!(contents.contains("<key>RunAtLoad</key>"));

        host.set_enabled(false).unwrap();
        assert!(!host.is_enabled());
        assert!(!plist.exists());

        // Disabling when already disabled is a no-op.
        host.set_enabled(false).unwrap();
        assert!(!host.is_enabled());

        let _ = fs::remove_dir_all(dir);
    }
}
