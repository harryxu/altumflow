use std::{
    fs,
    io::Read,
    path::Path,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

use sha2::{Digest, Sha256};

pub fn download_file(
    url: &str,
    path: &Path,
    bytes: u64,
    hash: &str,
    cancel: &AtomicBool,
    progress: impl FnMut(u64),
) -> Result<(), String> {
    fetch(url, path, bytes, 900, cancel, progress)?;
    verify(path, bytes, hash)
}

pub fn fetch(
    url: &str,
    path: &Path,
    bytes: u64,
    timeout: u32,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<(), String> {
    let mut curl = Command::new("curl");
    curl.args([
        "-q",
        "--fail",
        "--silent",
        "--location",
        "--proto",
        "=https",
        "--connect-timeout",
        "20",
        "--max-time",
    ])
    .arg(timeout.to_string())
    .arg("--max-filesize")
    .arg(bytes.to_string())
    .arg("--output")
    .arg(path)
    .arg(url);
    run(
        &mut curl,
        cancel,
        || {
            if let Ok(meta) = path.metadata() {
                progress(meta.len());
            }
        },
        "Download failed. Check curl and your connection.",
    )
}

pub fn verify(path: &Path, size: u64, expected: &str) -> Result<(), String> {
    let mut hash = Sha256::new();
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut buf = [0u8; 32768];
    let mut count = 0;
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        count += n as u64;
    }
    let digest = hex::encode(hash.finalize());
    if count != size || digest != expected {
        return Err("The download failed verification. Please retry.".into());
    }
    Ok(())
}

pub(crate) fn run(
    cmd: &mut Command,
    cancel: &AtomicBool,
    mut tick: impl FnMut(),
    error: &str,
) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled.".into());
    }
    let mut child = cmd
        .stdin(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("{error} {e}"))?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => return Err(error.to_owned()),
            Ok(None) => tick(),
            Err(_) => break,
        }
        thread::sleep(Duration::from_millis(150));
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(if cancel.load(Ordering::Relaxed) {
        "Cancelled."
    } else {
        error
    }
    .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_incomplete_and_corrupt_content() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("download");
        let hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        fs::write(&file, b"abc").unwrap();
        verify(&file, 3, hash).unwrap();
        assert!(verify(&file, 4, hash).is_err());
        fs::write(&file, b"bad").unwrap();
        assert!(verify(&file, 3, hash).is_err());
    }
}
