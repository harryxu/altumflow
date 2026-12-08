use std::{
    env, fs,
    io::Write as _,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context as _, Result, ensure};
use ashpd::zbus::connection::Builder;

use super::APP_ID;

pub(super) async fn set_popup_pinned(pinned: bool) -> Result<()> {
    let runtime = env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is required")?;
    let pid = std::process::id();
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let path = PathBuf::from(runtime).join(format!("altumflow-pin-{pid}-{stamp}.js"));
    let mut file = fs::File::create_new(&path)?;
    let written = write!(
        file,
        r#"
const popup = workspace.windowList().find(window =>
    window.pid === {pid} && String(window.resourceClass) === "{APP_ID}");
if (!popup) throw new Error("Translation popup was not found");
popup.keepAbove = {pinned};
if (popup.keepAbove !== {pinned}) throw new Error("Could not change popup stacking order");
"#
    );
    drop(file);
    let result = match written {
        Ok(()) => run_script(&path).await,
        Err(error) => Err(error.into()),
    };
    let _ = fs::remove_file(path);
    result
}

async fn run_script(path: &Path) -> Result<()> {
    let path = path.to_str().context("KWin script path is not UTF-8")?;
    let connection = Builder::session()?
        .method_timeout(Duration::from_secs(2))
        .build()
        .await?;
    let kwin = "org.kde.KWin";
    let id: i32 = connection
        .call_method(
            Some(kwin),
            "/Scripting",
            Some("org.kde.kwin.Scripting"),
            "loadScript",
            &(path, path),
        )
        .await?
        .body()
        .deserialize()?;
    ensure!(id >= 0, "KWin did not load the popup script");
    let object = format!("/Scripting/Script{id}");
    let result = connection
        .call_method(
            Some(kwin),
            object.as_str(),
            Some("org.kde.kwin.Script"),
            "run",
            &(),
        )
        .await;
    let _ = connection
        .call_method(
            Some(kwin),
            "/Scripting",
            Some("org.kde.kwin.Scripting"),
            "unloadScript",
            &(path,),
        )
        .await;
    result?;
    Ok(())
}
