use std::{path::Path, process::Command};

use super::release::Package;
use anyhow::{Result, ensure};

#[cfg(target_os = "macos")]
pub fn open_image(package: &Package, path: &Path) -> Result<()> {
    package.verify(path)?;
    ensure!(
        Command::new("/usr/bin/open").arg(path).status()?.success(),
        "Could not open the disk image."
    );
    Ok(())
}

#[cfg(any(target_os = "linux", test))]
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};

#[cfg(target_os = "linux")]
pub fn appimage() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("APPIMAGE")?);
    let root = PathBuf::from(std::env::var_os("APPDIR")?);
    (path.is_absolute()
        && path.symlink_metadata().ok()?.is_file()
        && std::env::current_exe().ok()? == root.join("usr/bin/altumflow"))
    .then_some(path)
}

#[cfg(any(target_os = "linux", test))]
pub struct Replacement {
    path: PathBuf,
    backup: PathBuf,
}

#[cfg(any(target_os = "linux", test))]
pub fn replace(package: &Package, source: &Path, path: PathBuf) -> Result<Replacement> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Invalid AppImage path."))?;
    ensure!(
        path.symlink_metadata()?.is_file() && source != path,
        "Invalid AppImage target."
    );
    let staged = tempfile::NamedTempFile::new_in(parent)?;
    fs::copy(source, staged.path())?;
    package.verify(staged.path())?;
    staged
        .as_file()
        .set_permissions(fs::Permissions::from_mode(0o755))?;
    staged.as_file().sync_all()?;
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{}.bak", env!("CARGO_PKG_VERSION")));
    let backup = PathBuf::from(name);
    fs::hard_link(&path, &backup)?;
    if let Err(error) = staged.persist(&path) {
        let _ = fs::remove_file(&backup);
        return Err(error.into());
    }
    Ok(Replacement { path, backup })
}

#[cfg(any(target_os = "linux", test))]
impl Replacement {
    pub fn restart(self) -> Result<()> {
        if let Err(error) = Command::new(&self.path)
            .env_remove("APPDIR")
            .env_remove("APPIMAGE")
            .spawn()
        {
            fs::rename(self.backup, self.path)?;
            return Err(error.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appimage_replacement_verifies_before_swap_and_preserves_the_old_version() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("download");
        let target = dir.path().join("original");
        let package: Package = serde_json::from_value(serde_json::json!({
            "file": "test.AppImage", "size": 3,
            "sha256": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        }))
        .unwrap();
        fs::write(&target, b"old").unwrap();
        fs::write(&source, b"bad").unwrap();
        assert!(replace(&package, &source, target.clone()).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"old");
        fs::write(&source, b"abc").unwrap();
        let replacement = replace(&package, &source, target.clone()).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"abc");
        assert_eq!(fs::read(&replacement.backup).unwrap(), b"old");
        assert!(replace(&package, &source, target.clone()).is_err());
        fs::remove_file(&target).unwrap();
        assert!(replacement.restart().is_err());
        assert_eq!(fs::read(&target).unwrap(), b"old");
    }
}
