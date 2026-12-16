use std::{
    fs, io,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};

use rustix::fs::{CWD, RenameFlags, renameat_with};
use zip::ZipArchive;

use super::voices::{download_file, run, verify};

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
include!("package.rs");
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
include!("package_linux_arm64.rs");
#[cfg(target_os = "macos")]
include!("package_macos.rs");

const REQUIRED_FILES: &[&str] = &[
    "piper-worker",
    "espeak-ng-data/phondata",
    #[cfg(target_os = "linux")]
    "lib/libpiper.so",
    #[cfg(target_os = "linux")]
    "lib/libonnxruntime.so.1",
    #[cfg(target_os = "macos")]
    "lib/libpiper.dylib",
    #[cfg(target_os = "macos")]
    "lib/libonnxruntime.1.dylib",
];

pub(super) const BYTES: Option<u64> = Some(SIZE);
pub(super) const INSTRUCTIONS: &str = "Piper reads text locally. Downloading a voice installs the engine first if needed. Japanese includes an OpenJTalk dictionary.";
pub(super) const ERROR: &str = "Reinstall the Piper engine in Speech settings.";

const DICTIONARY_URL: &str = "https://files.pythonhosted.org/packages/70/13/efdbebfc28c1b6c0844088779d95216da7684ca9bcda57833a968d1d8e9c/pyopenjtalk_plus-0.4.1.post10-cp311-cp311-manylinux_2_24_x86_64.manylinux_2_28_x86_64.whl";
const DICTIONARY_HASH: &str = "239c2fe9d6fb97a3c14ccfaabee91f44c7953d36b34249c7e05884eecbebc93d";
pub(super) const DICTIONARY_BYTES: u64 = 32_573_858;
const DICTIONARY_FILES: [&str; 5] = ["sys.dic", "matrix.bin", "char.bin", "unk.dic", "COPYING"];

pub(super) fn command(root: &Path) -> Command {
    Command::new(root.join("native/piper-worker"))
}

#[cfg(target_os = "macos")]
const PLATFORM: &str = "macos-arm64";
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const PLATFORM: &str = "linux-x86_64";
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const PLATFORM: &str = "linux-arm64";

#[cfg(target_os = "macos")]
const LEGACY_HASH: Option<&str> =
    Some("9e42bfb25414c038bc44bba09189eec30042abe2b53e1fc670549dda40b99cb5");
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const LEGACY_HASH: Option<&str> = None;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const LEGACY_HASH: Option<&str> =
    Some("74783116bbd47eee3a2fac5cd88efde9ea75ec69537011ea5d79393dcc3ec2ac");

#[derive(serde::Deserialize, serde::Serialize)]
struct Installation {
    version: semver::Version,
    protocol_version: u32,
    platform: String,
    sha256: String,
}

impl Installation {
    fn compatible(&self) -> bool {
        self.protocol_version.to_string() == include_str!("protocol-version").trim()
    }
}

enum Local {
    Missing,
    Damaged,
    Present(Installation),
}

fn local(root: &Path) -> Local {
    let dir = root.join("native");
    if !dir.exists() {
        return Local::Missing;
    }
    if !REQUIRED_FILES.iter().all(|file| {
        dir.join(file).metadata().is_ok_and(|meta| {
            meta.is_file()
                && meta.len() > 0
                && (*file != "piper-worker" || meta.permissions().mode() & 0o111 != 0)
        })
    }) {
        return Local::Damaged;
    }
    let record = dir.join("installed.json");
    if !record.exists()
        && let Some(hash) = LEGACY_HASH
        && fs::read_to_string(dir.join("ready")).as_deref().ok() == Some(hash)
    {
        return Local::Present(Installation {
            version: "0.1.0-legacy".parse().unwrap(),
            protocol_version: 1,
            platform: PLATFORM.into(),
            sha256: hash.into(),
        });
    }
    match fs::read(record)
        .ok()
        .and_then(|data| serde_json::from_slice::<Installation>(&data).ok())
    {
        Some(record)
            if record.platform == PLATFORM
                && record.sha256.len() == 64
                && record.sha256.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            Local::Present(record)
        }
        _ => Local::Damaged,
    }
}

pub(super) fn missing(root: &Path) -> bool {
    matches!(local(root), Local::Missing)
}

pub fn installed(root: &Path) -> bool {
    matches!(local(root), Local::Present(record) if record.compatible())
}

pub(super) fn after_install() -> (String, &'static str) {
    (format!("Version {VERSION} · Installed"), "Reinstall")
}

pub(super) fn setup(root: &Path) -> (String, &'static str) {
    describe(local(root), VERSION)
}

fn describe(local: Local, recommended: &str) -> (String, &'static str) {
    match local {
        Local::Missing => (String::new(), "Install Piper"),
        Local::Damaged => ("Installation damaged".into(), "Repair"),
        Local::Present(record) => {
            let version = &record.version;
            let status = if !record.compatible() {
                "Update required"
            } else {
                use std::cmp::Ordering;
                match version.cmp_precedence(&recommended.parse().unwrap()) {
                    Ordering::Less => "Update available",
                    Ordering::Equal => {
                        return (format!("Version {version} · Installed"), "Reinstall");
                    }
                    Ordering::Greater => return (format!("Version {version} · Installed"), ""),
                }
            };
            (format!("{status} · {version} → {recommended}"), "Update")
        }
    }
}

fn verify_worker(worker: &Path) -> Result<Installation, String> {
    let record = Installation {
        version: VERSION.parse().map_err(|_| "Invalid worker version.")?,
        protocol_version: PROTOCOL,
        platform: PLATFORM.into(),
        sha256: SHA256.into(),
    };
    if !record.compatible() {
        return Err("Unsupported Piper protocol.".into());
    }
    // The original pinned archives predate the version commands.
    if Some(SHA256) != LEGACY_HASH {
        for (flag, expected) in [
            ("--version", VERSION.to_owned()),
            ("--protocol-version", PROTOCOL.to_string()),
        ] {
            let output = Command::new(worker)
                .arg(flag)
                .output()
                .map_err(|e| e.to_string())?;
            if !output.status.success()
                || String::from_utf8_lossy(&output.stdout).trim() != expected
            {
                return Err(format!("Piper worker {flag} does not match the release."));
            }
        }
    }
    Ok(record)
}

fn publish(staged: &Path, dest: &Path, cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled.".into());
    }
    // Exchange directories on reinstall. The staging guard then removes the old version.
    let flags = if dest.exists() {
        RenameFlags::EXCHANGE
    } else {
        RenameFlags::NOREPLACE
    };
    renameat_with(CWD, staged, CWD, dest, flags).map_err(|e| e.to_string())
}

pub fn install(root: &Path, cancel: &AtomicBool, progress: impl FnMut(u64)) -> Result<(), String> {
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let staging = tempfile::tempdir_in(root).map_err(|e| e.to_string())?;
    let archive = staging.path().join(ARCHIVE);
    let mut local = root.join(ARCHIVE);
    // A source checkout can exercise the same verified install before publication.
    if cfg!(debug_assertions) && !local.exists() {
        local = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(ARCHIVE);
    }
    if local.is_file() {
        fs::copy(local, &archive).map_err(|e| e.to_string())?;
        verify(&archive, SIZE, SHA256)?;
    } else {
        download_file(
            &format!("{RELEASE}/{ARCHIVE}"),
            &archive,
            SIZE,
            SHA256,
            cancel,
            progress,
        )?;
    }
    let dir = staging.path().join("native");
    let file = fs::File::open(archive).map_err(|e| e.to_string())?;
    ZipArchive::new(file)
        .and_then(|mut zip| zip.extract(&dir))
        .map_err(|e| e.to_string())?;
    let worker = dir.join("piper-worker");
    fs::set_permissions(&worker, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    run(
        Command::new(&worker).arg("--check"),
        cancel,
        || {},
        "The Piper engine cannot run on this system.",
    )?;
    let record = verify_worker(&worker)?;
    fs::write(
        dir.join("installed.json"),
        serde_json::to_vec(&record).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    publish(&dir, &root.join("native"), cancel)
}

pub(super) fn dictionary_installed(root: &Path) -> bool {
    let dir = root.join("openjtalk");
    DICTIONARY_FILES.iter().all(|name| dir.join(name).is_file())
}

pub(super) fn install_dictionary(
    root: &Path,
    staging: &Path,
    cancel: &AtomicBool,
    progress: impl FnMut(u64),
) -> Result<(), String> {
    // Only extract the training-compatible MeCab data. No Python code is installed.
    let archive = staging.join("dictionary.whl");
    download_file(
        DICTIONARY_URL,
        &archive,
        DICTIONARY_BYTES,
        DICTIONARY_HASH,
        cancel,
        progress,
    )?;
    let dir = staging.join("openjtalk");
    fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let file = fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut zip = ZipArchive::new(file).map_err(|e| e.to_string())?;
    for name in DICTIONARY_FILES {
        let mut entry = zip
            .by_name(&format!("pyopenjtalk/dictionary/{name}"))
            .map_err(|e| e.to_string())?;
        let mut output = fs::File::create(dir.join(name)).map_err(|e| e.to_string())?;
        io::copy(&mut entry, &mut output).map_err(|e| e.to_string())?;
    }
    publish(&dir, &root.join("openjtalk"), cancel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_recommendations_are_separate_from_playback_compatibility() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("native");
        assert!(missing(root.path()));
        assert_eq!(setup(root.path()).1, "Install Piper");
        for name in REQUIRED_FILES {
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "test").unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        if let Some(hash) = LEGACY_HASH {
            fs::write(dir.join("ready"), hash).unwrap();
            assert!(installed(root.path()));
            assert_eq!(describe(local(root.path()), "0.1.0").1, "Update");
        } else {
            assert_eq!(setup(root.path()).1, "Repair");
        }
        let record = dir.join("installed.json");
        for (version, protocol, playable, status, action) in [
            ("0.9.0", 1, true, "Update available", "Update"),
            ("0.10.0", 1, true, "Installed", "Reinstall"),
            ("0.11.0", 1, true, "Installed", ""),
            ("0.9.0", 0, false, "Update required", "Update"),
        ] {
            let info = serde_json::json!({
                "version": version, "protocol_version": protocol,
                "platform": PLATFORM, "sha256": "a".repeat(64)
            });
            fs::write(&record, info.to_string()).unwrap();
            assert!(!missing(root.path()));
            assert_eq!(installed(root.path()), playable);
            let (label, button) = describe(local(root.path()), "0.10.0");
            assert!(label.contains(version) && label.contains(status));
            assert_eq!(button, action);
        }
        fs::write(&record, "invalid").unwrap();
        assert!(!missing(root.path()));
        assert!(!installed(root.path()));
        assert_eq!(setup(root.path()).1, "Repair");
    }

    #[test]
    fn failed_or_cancelled_reinstall_keeps_the_previous_engine() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("native");
        fs::create_dir(&dir).unwrap();
        let record = serde_json::json!({
            "version": VERSION, "protocol_version": PROTOCOL,
            "platform": PLATFORM, "sha256": SHA256
        });
        fs::write(dir.join("installed.json"), record.to_string()).unwrap();
        for name in REQUIRED_FILES {
            assert!(!installed(root.path()), "missing {name}");
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "old").unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert!(installed(root.path()));
        fs::write(root.path().join(ARCHIVE), "truncated").unwrap();
        assert!(install(root.path(), &AtomicBool::new(false), |_| panic!()).is_err());
        let stage = tempfile::tempdir_in(root.path()).unwrap();
        fs::write(stage.path().join("piper-worker"), "new").unwrap();
        assert!(publish(stage.path(), &dir, &AtomicBool::new(true)).is_err());
        assert!(installed(root.path()));
        publish(stage.path(), &dir, &AtomicBool::new(false)).unwrap();
        assert_eq!(fs::read(dir.join("piper-worker")).unwrap(), b"new");
        assert_eq!(fs::read(stage.path().join("piper-worker")).unwrap(), b"old");
    }
}
