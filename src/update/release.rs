use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use altumflow::download;
use anyhow::{Context, Result, ensure};
use ring::signature::{ED25519, UnparsedPublicKey};
use semver::Version;
use serde::Deserialize;

const RELEASES: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases");
const MAX_PACKAGE: u64 = 512 * 1024 * 1024;

pub fn public_key() -> Option<&'static str> {
    option_env!("ALTUMFLOW_UPDATE_PUBLIC_KEY").filter(|value| !value.is_empty())
}

#[derive(Deserialize)]
struct Manifest {
    schema: u32,
    version: Version,
    platforms: HashMap<String, Package>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Package {
    file: String,
    pub size: u64,
    sha256: String,
}

#[derive(Clone, Debug)]
pub struct Release {
    pub version: Version,
    pub package: Option<Package>,
}

impl Release {
    pub fn notes_url(&self) -> String {
        format!("{RELEASES}/tag/v{}", self.version)
    }

    pub fn download(&self, cancel: &AtomicBool, progress: impl FnMut(u64)) -> Result<PathBuf> {
        let package = self.package.as_ref().context("No compatible package.")?;
        let url = format!("{RELEASES}/download/v{}/{}", self.version, package.file);
        let directory = std::env::home_dir()
            .context("Home directory unavailable.")?
            .join("Downloads");
        package.save(&directory, cancel, |path| {
            download::fetch(&url, path, package.size, 900, cancel, progress)
                .map_err(anyhow::Error::msg)
        })
    }
}

impl Package {
    fn save(
        &self,
        directory: &Path,
        cancel: &AtomicBool,
        fetch: impl FnOnce(&Path) -> Result<()>,
    ) -> Result<PathBuf> {
        fs::create_dir_all(directory)?;
        let path = directory.join(&self.file);
        if path.try_exists()? {
            self.verify(&path)
                .context("A different file already exists in Downloads. Move it and retry.")?;
            return Ok(path);
        }
        let pending = tempfile::NamedTempFile::new_in(directory)?;
        fetch(pending.path())?;
        self.verify(pending.path())?;
        ensure!(!cancel.load(Ordering::Relaxed), "Cancelled.");
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::PermissionsExt;
            pending
                .as_file()
                .set_permissions(fs::Permissions::from_mode(0o755))?;
        }
        pending.persist_noclobber(&path)?;
        Ok(path)
    }

    pub fn verify(&self, path: &Path) -> Result<()> {
        ensure!(
            path.symlink_metadata()?.is_file(),
            "Expected a regular update file."
        );
        download::verify(path, self.size, &self.sha256).map_err(anyhow::Error::msg)
    }
}

pub fn check() -> Result<Option<Release>> {
    let get = |name: &str, limit| -> Result<Vec<u8>> {
        let file = tempfile::NamedTempFile::new()?;
        let url = format!("{RELEASES}/latest/download/{name}");
        download::fetch(
            &url,
            file.path(),
            limit,
            30,
            &AtomicBool::new(false),
            |_| {},
        )
        .map_err(anyhow::Error::msg)?;
        ensure!(
            file.as_file().metadata()?.len() <= limit,
            "Update data too large."
        );
        Ok(fs::read(file.path())?)
    };
    let bytes = get("latest.json", 64 * 1024)?;
    let signature = public_key()
        .map(|_| get("latest.json.sig", 64))
        .transpose()?;
    let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    parse(
        &bytes,
        public_key().zip(signature.as_deref()),
        &platform,
        env!("CARGO_PKG_VERSION"),
    )
}

fn parse(
    bytes: &[u8],
    signed: Option<(&str, &[u8])>,
    platform: &str,
    current: &str,
) -> Result<Option<Release>> {
    if let Some((key, signature)) = signed {
        let key = hex::decode(key).context("Invalid update public key.")?;
        UnparsedPublicKey::new(&ED25519, key)
            .verify(bytes, signature)
            .map_err(|_| anyhow::anyhow!("Update signature verification failed."))?;
    }
    let mut data: Manifest = serde_json::from_slice(bytes).context("Invalid update manifest.")?;
    ensure!(
        data.schema == 1 && data.version.pre.is_empty() && data.version.build.is_empty(),
        "Unsupported update manifest."
    );
    if data
        .version
        .cmp_precedence(&Version::parse(current)?)
        .is_le()
    {
        return Ok(None);
    }
    // Source builds without an embedded key can show a version and a GitHub link only.
    let package = signed.and_then(|_| data.platforms.remove(platform));
    if let Some(package) = &package {
        let suffix = match platform {
            "macos-aarch64" => "aarch64.dmg",
            "linux-x86_64" => "x86_64.AppImage",
            "linux-aarch64" => "aarch64.AppImage",
            _ => anyhow::bail!("Unsupported update platform."),
        };
        ensure!(
            package.file == format!("Altumflow-{}-{suffix}", data.version)
                && (1..=MAX_PACKAGE).contains(&package.size)
                && package.sha256.len() == 64
                && package.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid update package."
        );
    }
    Ok(Some(Release {
        version: data.version,
        package,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use serde_json::json;

    fn manifest() -> serde_json::Value {
        json!({
            "schema": 1,
            "version": "0.10.0",
            "platforms": {
                "linux-x86_64": {
                    "file": "Altumflow-0.10.0-x86_64.AppImage",
                    "size": 3,
                    "sha256": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
                },
                "linux-aarch64": {
                    "file": "Altumflow-0.10.0-aarch64.AppImage",
                    "size": 4, "sha256": "b".repeat(64)
                },
                "macos-aarch64": {
                    "file": "Altumflow-0.10.0-aarch64.dmg",
                    "size": 5, "sha256": "c".repeat(64)
                }
            }
        })
    }

    fn signed(data: serde_json::Value, platform: &str) -> Result<Option<Release>> {
        let pair = Ed25519KeyPair::from_seed_unchecked(&[42; 32]).unwrap();
        let key = hex::encode(pair.public_key());
        let bytes = serde_json::to_vec(&data)?;
        parse(
            &bytes,
            Some((&key, pair.sign(&bytes).as_ref())),
            platform,
            "0.9.0",
        )
    }

    #[test]
    fn only_complete_verified_downloads_become_visible_and_existing_files_are_preserved() {
        let package = signed(manifest(), "linux-x86_64")
            .unwrap()
            .unwrap()
            .package
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let save = |contents: &[u8]| {
            package.save(dir.path(), &cancel, |path| Ok(fs::write(path, contents)?))
        };
        assert!(save(b"corrupt").is_err());
        cancel.store(true, Ordering::Relaxed);
        assert!(save(b"abc").is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        cancel.store(false, Ordering::Relaxed);
        let path = save(b"abc").unwrap();
        assert_eq!(
            package
                .save(dir.path(), &cancel, |_| panic!("duplicate download"))
                .unwrap(),
            path
        );
        fs::write(&path, b"existing").unwrap();
        assert!(save(b"abc").is_err());
        assert_eq!(fs::read(path).unwrap(), b"existing");
    }

    #[test]
    fn selects_only_verified_compatible_packages() {
        for (platform, expected) in [
            ("linux-x86_64", 3),
            ("linux-aarch64", 4),
            ("macos-aarch64", 5),
        ] {
            let release = signed(manifest(), platform).unwrap().unwrap();
            assert_eq!(release.package.unwrap().size, expected);
        }
        assert!(
            signed(manifest(), "macos-x86_64")
                .unwrap()
                .unwrap()
                .package
                .is_none()
        );
        let bytes = serde_json::to_vec(&manifest()).unwrap();
        assert!(
            parse(&bytes, None, "linux-x86_64", "0.9.0")
                .unwrap()
                .unwrap()
                .package
                .is_none()
        );
        assert!(
            parse(
                &bytes,
                Some((&"a".repeat(64), &[0; 64])),
                "linux-x86_64",
                "0.9.0"
            )
            .is_err()
        );
        for current in ["0.10.0", "0.10.0+local", "1.0.0"] {
            assert!(
                parse(&bytes, None, "linux-x86_64", current)
                    .unwrap()
                    .is_none()
            );
        }
    }

    #[test]
    fn rejects_invalid_manifests_even_with_valid_signatures() {
        for version in ["0.11.0-beta.1", "piper-v2.0.0", "0.11.0+build"] {
            let mut data = manifest();
            data["version"] = json!(version);
            assert!(signed(data, "linux-x86_64").is_err());
        }
        for (field, value) in [
            ("file", json!("../app")),
            ("size", json!(0)),
            ("size", json!(MAX_PACKAGE + 1)),
            ("sha256", json!("bad")),
        ] {
            let mut data = manifest();
            data["platforms"]["linux-x86_64"][field] = value;
            assert!(signed(data, "linux-x86_64").is_err());
        }
    }
}
