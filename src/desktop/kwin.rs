use std::{
    env, fs,
    io::Write as _,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context as _, Result, ensure};
use ashpd::zbus::{Connection, connection::Builder};

use super::APP_ID;

const KWIN_BUS: &str = "org.kde.KWin";
const KWIN_SCRIPTING_PATH: &str = "/Scripting";
const KWIN_SCRIPTING_INTERFACE: &str = "org.kde.kwin.Scripting";

static SCRIPT_LOADED_FOR_WORKER: AtomicBool = AtomicBool::new(false);

fn popup_script_name(session_owner_pid: u32) -> String {
    format!("altumflow-popup-{session_owner_pid}")
}

pub(super) async fn prepare_popup(session_owner_pid: u32) -> Result<()> {
    let connection = connect().await?;
    let plugin_name = popup_script_name(session_owner_pid);
    let loaded: bool = connection
        .call_method(
            Some(KWIN_BUS),
            KWIN_SCRIPTING_PATH,
            Some(KWIN_SCRIPTING_INTERFACE),
            "isScriptLoaded",
            &(plugin_name.as_str(),),
        )
        .await?
        .body()
        .deserialize()?;
    if loaded {
        if SCRIPT_LOADED_FOR_WORKER.load(Ordering::Relaxed) {
            return Ok(());
        }
        // A previous UI worker in this daemon session loaded the script with its
        // own PID. Reload so `altumflowPopupOwner` matches this worker's PID.
        let _ = connection
            .call_method(
                Some(KWIN_BUS),
                KWIN_SCRIPTING_PATH,
                Some(KWIN_SCRIPTING_INTERFACE),
                "unloadScript",
                &(plugin_name.as_str(),),
            )
            .await;
    }

    let pid = std::process::id();
    let script = format!(
        "const altumflowPopupOwner = {pid};\nconst altumflowPopupClass = {APP_ID:?};\n{}",
        include_str!("kwin_popup.js")
    );
    let path = write_temp_script("popup", &script)?;
    let result = load_and_run(&connection, &path, &plugin_name, false).await;
    let _ = fs::remove_file(path);
    if result.is_ok() {
        SCRIPT_LOADED_FOR_WORKER.store(true, Ordering::Relaxed);
    }
    result
}

pub(super) async fn set_popup_pinned(pinned: bool) -> Result<()> {
    let pid = std::process::id();
    let script = format!(
        r#"
const popup = workspace.windowList().find(window =>
    window.pid === {pid} && String(window.resourceClass) === "{APP_ID}");
if (!popup) throw new Error("Translation popup was not found");
popup.keepAbove = {pinned};
if (popup.keepAbove !== {pinned}) throw new Error("Could not change popup stacking order");
"#
    );
    let path = write_temp_script("pin", &script)?;
    let connection = connect().await;
    let result = match connection {
        Ok(connection) => {
            let plugin_name = path
                .to_str()
                .context("KWin script path is not UTF-8")?
                .to_owned();
            load_and_run(&connection, &path, &plugin_name, true).await
        }
        Err(error) => Err(error),
    };
    let _ = fs::remove_file(path);
    result
}

fn write_temp_script(kind: &str, contents: &str) -> Result<PathBuf> {
    let runtime = env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is required")?;
    let pid = std::process::id();
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let path = PathBuf::from(runtime).join(format!("altumflow-{kind}-{pid}-{stamp}.js"));
    let mut file = fs::File::create_new(&path)?;
    if let Err(error) = file.write_all(contents.as_bytes()) {
        drop(file);
        let _ = fs::remove_file(&path);
        return Err(error.into());
    }
    Ok(path)
}

async fn connect() -> Result<Connection> {
    Ok(Builder::session()?
        .method_timeout(Duration::from_secs(2))
        .build()
        .await?)
}

async fn load_and_run(
    connection: &Connection,
    path: &Path,
    plugin_name: &str,
    unload_after: bool,
) -> Result<()> {
    let path = path.to_str().context("KWin script path is not UTF-8")?;
    let id: i32 = connection
        .call_method(
            Some(KWIN_BUS),
            KWIN_SCRIPTING_PATH,
            Some(KWIN_SCRIPTING_INTERFACE),
            "loadScript",
            &(path, plugin_name),
        )
        .await?
        .body()
        .deserialize()?;
    ensure!(id >= 0, "KWin did not load the popup script");
    let object = format!("/Scripting/Script{id}");
    let result = connection
        .call_method(
            Some(KWIN_BUS),
            object.as_str(),
            Some("org.kde.kwin.Script"),
            "run",
            &(),
        )
        .await;
    if unload_after || result.is_err() {
        let _ = connection
            .call_method(
                Some(KWIN_BUS),
                KWIN_SCRIPTING_PATH,
                Some(KWIN_SCRIPTING_INTERFACE),
                "unloadScript",
                &(plugin_name,),
            )
            .await;
    }
    result?;
    Ok(())
}
