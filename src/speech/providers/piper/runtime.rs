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

const ARCHIVE: &str = "altumflow-piper-1.9.2-linux-x86_64.zip";
const RELEASE: &str = "https://github.com/harryxu/altumflow/releases/download/piper-1.9.2";
const SHA256: &str = "32237699fe2f769c15fe80baa00812fbc2c6a3f1737b6639141f118fae525282";
const SIZE: u64 = 18_137_022;
pub(super) const BYTES: Option<u64> = Some(SIZE);
pub(super) const INSTRUCTIONS: &str = "Piper reads text locally. Install the native engine (18.1 MB), then download a voice. Japanese includes an OpenJTalk dictionary.";
pub(super) const ERROR: &str = "Reinstall the Piper engine in Speech settings.";

const DICTIONARY_URL: &str = "https://files.pythonhosted.org/packages/70/13/efdbebfc28c1b6c0844088779d95216da7684ca9bcda57833a968d1d8e9c/pyopenjtalk_plus-0.4.1.post10-cp311-cp311-manylinux_2_24_x86_64.manylinux_2_28_x86_64.whl";
const DICTIONARY_HASH: &str = "239c2fe9d6fb97a3c14ccfaabee91f44c7953d36b34249c7e05884eecbebc93d";
pub(super) const DICTIONARY_BYTES: u64 = 32_573_858;
const DICTIONARY_FILES: [&str; 5] = ["sys.dic", "matrix.bin", "char.bin", "unk.dic", "COPYING"];

pub(super) fn command(root: &Path) -> Command {
    Command::new(root.join("native/piper-worker"))
}

pub fn installed(root: &Path) -> bool {
    let dir = root.join("native");
    fs::read_to_string(dir.join("ready")).is_ok_and(|s| s == SHA256)
        && [
            "piper-worker",
            "lib/libpiper.so",
            "lib/libonnxruntime.so.1",
            "espeak-ng-data/phondata",
        ]
        .iter()
        .all(|file| dir.join(file).is_file())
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
        Command::new(worker).arg("--check"),
        cancel,
        || {},
        "The Piper engine cannot run on this system.",
    )?;
    fs::write(dir.join("ready"), SHA256).map_err(|e| e.to_string())?;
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
    fn failed_or_cancelled_reinstall_keeps_the_previous_engine() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("native");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("ready"), SHA256).unwrap();
        assert!(!installed(root.path()));
        for name in [
            "piper-worker",
            "lib/libpiper.so",
            "lib/libonnxruntime.so.1",
            "espeak-ng-data/phondata",
        ] {
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "old").unwrap();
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
