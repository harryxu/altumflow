use super::{EngineSetup, EngineStatus};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
};
pub(super) const INSTRUCTIONS: &str = if cfg!(target_os = "linux") {
    "Piper reads text locally. Your first voice download uses uv to install Python and Piper if needed. Playback requires PortAudio."
} else {
    "Piper reads text locally. Your first voice download uses uv to install Python and Piper if needed."
};
pub(super) const ERROR: &str = "Check the Piper installation and PortAudio in Speech settings.";
pub(super) const BYTES: Option<u64> = None;

pub(super) fn command(root: &Path) -> Command {
    let mut command = Command::new(python(root));
    command.args(["-I", "-B", "-u", "-c", include_str!("worker.py")]);
    command
}

fn python(root: &Path) -> PathBuf {
    root.join("runtime/bin/python3")
}

pub(super) fn missing(root: &Path) -> bool {
    !installed(root)
}

pub fn installed(root: &Path) -> bool {
    python(root).is_file() && root.join("runtime/ready").is_file()
}

pub(super) fn after_install() -> EngineSetup {
    EngineSetup {
        status: EngineStatus::Installed,
        detail: String::new(),
        action: Some("Reinstall"),
    }
}

pub(super) fn setup(root: &Path) -> EngineSetup {
    if installed(root) {
        after_install()
    } else {
        EngineSetup::missing()
    }
}

pub fn install(root: &Path, cancel: &AtomicBool, _: impl FnMut(u64)) -> Result<(), String> {
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let uv = env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".local/bin/uv"))
        .into_iter()
        .chain([
            PathBuf::from("/opt/homebrew/bin/uv"),
            PathBuf::from("/usr/local/bin/uv"),
        ])
        .find(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("uv"));
    let runtime = root.join("runtime");
    let reinstall = python(root).is_file();
    if !reinstall {
        let mut create = Command::new(&uv);
        create
            .args(["--no-config", "venv", "--python", "3.11"])
            .arg(&runtime);
        crate::download::run(
            &mut create,
            cancel,
            || {},
            "Could not create the Piper environment. Install uv and retry.",
        )?;
    }
    let mut install = Command::new(uv);
    install
        .env("UV_HTTP_TIMEOUT", "180")
        .args(["--no-config", "pip", "install", "--python"])
        .arg(python(root))
        .args([
            "--only-binary",
            ":all:",
            "piper-tts[ja]==1.9.2",
            "sounddevice==0.5.3",
        ]);
    // An interrupted reinstall may have replaced only part of the environment.
    let ready = runtime.join("ready");
    if ready.exists() {
        fs::remove_file(&ready).map_err(|e| e.to_string())?;
    }
    if reinstall {
        install.arg("--reinstall");
    }
    crate::download::run(
        &mut install,
        cancel,
        || {},
        "Could not install Piper. Check uv and your connection.",
    )?;
    fs::write(ready, b"1.9.2").map_err(|e| e.to_string())
}
