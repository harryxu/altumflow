use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

use sha2::{Digest, Sha256};

use crate::Language;

// Pin both files to one revision of rhasspy/piper-voices. Each voice has its own MODEL_CARD.
const REVISION: &str = "58a8b9408e89ae616f72cdef2df05ebce43aa58d";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Voice {
    pub language: Language,
    pub name: &'static str,
    pub id: &'static str,
    pub bytes: u64,
    folder: &'static str,
    config_bytes: u64,
    model_hash: &'static str,
    config_hash: &'static str,
    pub(super) missing: &'static str,
}

pub const VOICES: [Voice; 6] = [
    Voice {
        language: Language::English,
        name: "Lessac (US)",
        id: "en_US-lessac-medium",
        folder: "en/en_US/lessac/medium",
        bytes: 63201294,
        config_bytes: 4885,
        model_hash: "5efe09e69902187827af646e1a6e9d269dee769f9877d17b16b1b46eeaaf019f",
        config_hash: "efe19c417bed055f2d69908248c6ba650fa135bc868b0e6abb3da181dab690a0",
        missing: "Download the English voice in Speech settings to use Piper.",
    },
    Voice {
        language: Language::Chinese,
        name: "Huayan",
        id: "zh_CN-huayan-medium",
        folder: "zh/zh_CN/huayan/medium",
        bytes: 63201294,
        config_bytes: 4822,
        model_hash: "9929917bf8cabb26fd528ea44d3a6699c11e87317a14765312420be230be0f3d",
        config_hash: "d521dc45504a8ccc99e325822b35946dd701840bfb07e3dbb31a40929ed6a82b",
        missing: "Download the Chinese voice in Speech settings to use Piper.",
    },
    Voice {
        language: Language::Japanese,
        name: "Hi-Fi Captain",
        id: "ja_JP-hi_fi_captain-medium",
        folder: "ja/ja_JP/hi_fi_captain/medium",
        bytes: 76753841,
        config_bytes: 6057,
        model_hash: "03353b7ccece261223ad74de482eb7fcc7477214eae481e4202350529082258c",
        config_hash: "e798dc33c968722517210bf9001330db7a0bf662dc55f68732663d1e46b3e3cb",
        missing: "Download the Japanese voice in Speech settings to use Piper.",
    },
    Voice {
        language: Language::Korean,
        name: "KSS",
        id: "ko_KR-kss-medium",
        folder: "ko/ko_KR/kss/medium",
        bytes: 63221984,
        config_bytes: 6222,
        model_hash: "4c734a734ae97d708ef94f147ad920d92b625a8a195b2c045ab3064c29ee0281",
        config_hash: "e48e17b31111ab49e1f2f22cd93954fb0cfdd22a5df338673ef776fd4d4d6508",
        missing: "Download the Korean voice in Speech settings to use Piper.",
    },
    Voice {
        language: Language::French,
        name: "SIWIS",
        id: "fr_FR-siwis-medium",
        folder: "fr/fr_FR/siwis/medium",
        bytes: 63221984,
        config_bytes: 6369,
        model_hash: "b1d946fd68d0347155fa59bce0a018924abbef3c1561181db45ca463d83963ef",
        config_hash: "3b3efdbcdcae930c40d8255527170ec5c87bf05e510b67f53d75fd028df40f43",
        missing: "Download the French voice in Speech settings to use Piper.",
    },
    Voice {
        language: Language::German,
        name: "Thorsten",
        id: "de_DE-thorsten-medium",
        folder: "de/de_DE/thorsten/medium",
        bytes: 63221984,
        config_bytes: 6455,
        model_hash: "fd270eb3d1ebf91d763f8a0f949b1b1bebdfefaea18c3aaf8577dd34536e064f",
        config_hash: "e5bb7410dcbbcc0be6f4544f6bc66612b315ab5cb3099ec44bb46d860bc7cca9",
        missing: "Download the German voice in Speech settings to use Piper.",
    },
];

impl Voice {
    pub fn model(self, root: &Path) -> PathBuf {
        root.join(format!("{}.onnx", self.id))
    }

    fn config(self, root: &Path) -> PathBuf {
        root.join(format!("{}.onnx.json", self.id))
    }

    pub fn download_size(self) -> u64 {
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        if self.language == Language::Japanese {
            return self.bytes + super::runtime::DICTIONARY_BYTES;
        }
        self.bytes
    }

    pub fn installed(self, root: &Path) -> bool {
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        if self.language == Language::Japanese && !super::runtime::dictionary_installed(root) {
            return false;
        }
        [
            (self.model(root), self.bytes),
            (self.config(root), self.config_bytes),
        ]
        .iter()
        .all(|(path, size)| {
            path.metadata()
                .is_ok_and(|m| m.is_file() && m.len() == *size)
        })
    }

    pub fn card_url(self) -> String {
        format!(
            "https://huggingface.co/rhasspy/piper-voices/blob/{REVISION}/{}/MODEL_CARD",
            self.folder
        )
    }

    pub fn download(
        self,
        root: &Path,
        cancel: &AtomicBool,
        mut progress: impl FnMut(u64),
    ) -> Result<(), String> {
        fs::create_dir_all(root).map_err(|e| e.to_string())?;
        let staging = tempfile::tempdir_in(root).map_err(|e| e.to_string())?;
        let config = self.config(staging.path());
        let model = self.model(staging.path());
        for (path, bytes, hash) in [
            (&config, self.config_bytes, self.config_hash),
            (&model, self.bytes, self.model_hash),
        ] {
            let url = format!(
                "https://huggingface.co/rhasspy/piper-voices/resolve/{REVISION}/{}/{}",
                self.folder,
                path.file_name().unwrap().to_string_lossy()
            );
            download_file(&url, path, bytes, hash, cancel, |n| {
                if path == &model {
                    progress(n);
                }
            })?;
        }
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        if self.language == Language::Japanese {
            super::runtime::install_dictionary(root, staging.path(), cancel, |n| {
                progress(self.bytes + n)
            })?;
        }
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled.".into());
        }
        // Publish the model last so a failed transfer never advertises a new voice.
        fs::rename(config, self.config(root))
            .and_then(|_| fs::rename(model, self.model(root)))
            .map_err(|e| format!("Could not save the voice: {e}"))
    }
}

pub(super) fn download_file(
    url: &str,
    path: &Path,
    bytes: u64,
    hash: &str,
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
        "900",
        "--max-filesize",
    ])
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
        "Could not download Piper data. Check curl and your connection.",
    )?;
    verify(path, bytes, hash)
}

pub(super) fn verify(path: &Path, size: u64, expected: &str) -> Result<(), String> {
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
    let digest: String = hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if count != size || digest != expected {
        return Err("The Piper download failed verification. Please retry.".into());
    }
    Ok(())
}

pub(super) fn run(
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
    fn a_voice_requires_both_files_and_survives_cancelled_downloads() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let voice = Voice {
            bytes: 3,
            config_bytes: 2,
            ..VOICES[0]
        };
        fs::write(voice.model(root), b"abc").unwrap();
        assert!(!voice.installed(root));
        fs::write(voice.config(root), "{}").unwrap();
        assert!(voice.installed(root));
        assert!(
            voice
                .download(root, &AtomicBool::new(true), |_| panic!())
                .is_err()
        );
        assert_eq!(fs::read(voice.model(root)).unwrap(), b"abc");
        assert_eq!(fs::read_dir(root).unwrap().count(), 2);
    }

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
