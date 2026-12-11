use std::{env, fs, sync::Arc};

pub use altumflow_ipc::APP_ID;
use anyhow::{Context as _, Result, bail};
use futures_lite::future::block_on;

mod kwin;

/// Desktop compositor seam used by the translation popup.
pub trait PopupHost: Send + Sync {
    /// Returns `true` when the desktop compositor manages auto-dismiss and
    /// initial pin restoration out-of-process.
    fn manages_dismiss_and_pin_on_open(&self) -> bool;

    /// Applies the popup's always-on-top pin state in the desktop compositor.
    /// Call from a background executor because this may perform blocking IPC.
    fn set_pinned(&self, pinned: bool, auto_dismiss: bool) -> Result<()>;
}

pub fn system_popup_host(session_owner_pid: u32) -> Arc<dyn PopupHost> {
    Arc::new(SystemPopupHost { session_owner_pid })
}

struct SystemPopupHost {
    session_owner_pid: u32,
}

impl PopupHost for SystemPopupHost {
    fn manages_dismiss_and_pin_on_open(&self) -> bool {
        is_hyprland()
    }

    fn set_pinned(&self, pinned: bool, auto_dismiss: bool) -> Result<()> {
        set_popup_pinned(self.session_owner_pid, pinned, auto_dismiss)
    }
}

#[cfg(target_os = "linux")]
fn is_hyprland() -> bool {
    env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| {
        desktop
            .split(':')
            .any(|name| name.eq_ignore_ascii_case("Hyprland"))
    }) && env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|id| !id.is_empty())
}

#[cfg(target_os = "linux")]
pub fn focus_popup() -> bool {
    if !is_hyprland() {
        return false;
    }
    let pid = std::process::id();
    let script = format!(
        r#"
for _, window in ipairs(hl.get_windows()) do
    if window.pid == {pid} and window.class == "{APP_ID}" then
        hl.dispatch(hl.dsp.focus({{ window = window }}))
        local active = hl.get_active_window()
        return active ~= nil and active.address == window.address
    end
end
return false
"#
    );
    std::process::Command::new("hyprctl")
        .args(["repl", &script])
        .output()
        .is_ok_and(|output| output.status.success() && output.stdout.trim_ascii() == b"true")
}

#[cfg(not(target_os = "linux"))]
fn is_hyprland() -> bool {
    false
}

#[cfg(not(target_os = "linux"))]
pub fn focus_popup() -> bool {
    false
}

#[cfg(target_os = "linux")]
fn is_kde() -> bool {
    env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| {
        desktop
            .split(':')
            .any(|name| name.eq_ignore_ascii_case("KDE"))
    })
}

#[cfg(target_os = "linux")]
fn is_omarchy() -> bool {
    let os_release = fs::read_to_string("/etc/os-release")
        .or_else(|_| fs::read_to_string("/usr/lib/os-release"));
    os_release.is_ok_and(|release| {
        release.lines().any(|line| {
            line.strip_prefix("ID=")
                .is_some_and(|id| id.trim_matches(['"', '\'']) == "omarchy")
        })
    })
}

#[cfg(target_os = "linux")]
pub fn prepare_popup(session_owner_pid: u32, auto_dismiss: bool, pinned: bool) -> Result<()> {
    if is_hyprland() {
        let mut script = String::new();
        if is_omarchy() {
            let class = APP_ID.replace('.', "\\.");
            script.push_str(&format!(
                r#"
local class = [[^{class}$]]
local registered = false
for _, pattern in ipairs(o.floating_apps.class) do
    if pattern == class then registered = true; break end
end
if not registered then
    o.window(class, {{ name = "altumflow-runtime-popup", float = true }})
end
local frame = {{
    name = "altumflow-runtime-popup-frame",
    match = {{ class = class }},
    border_size = 0,
    no_shadow = false,
}}
if hl.plugin.hyprbars then
    frame["hyprbars:no_bar"] = true
end
hl.window_rule(frame)
"#
            ));
        }
        let window_pid = std::process::id();
        script.push_str(&format!(
            "altumflow_popup_policy = altumflow_popup_policy or {{}}\n\
             if altumflow_popup_policy.session ~= {session_owner_pid} then\n\
                 altumflow_popup_policy.last_position = nil\n\
             end\n\
             altumflow_popup_policy.session = {session_owner_pid}\n\
             altumflow_popup_policy.owner = {window_pid}\n\
             altumflow_popup_policy.class = {APP_ID:?}\n\
             altumflow_popup_policy.auto_dismiss = {auto_dismiss}\n\
             altumflow_popup_policy.pinned = {pinned}\n"
        ));
        script.push_str(include_str!("hyprland_popup.lua"));
        // Restore the runtime rules before each open in case Omarchy reloaded.
        let output = std::process::Command::new("hyprctl")
            .args(["eval", &script])
            .output()
            .context("Could not run hyprctl")?;
        if !output.status.success() || String::from_utf8_lossy(&output.stdout).trim() != "ok" {
            bail!(
                "Hyprland did not accept the Altumflow popup configuration: {}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
        }
        return Ok(());
    }
    if is_kde() {
        return block_on(kwin::prepare_popup(session_owner_pid));
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn prepare_popup(_session_owner_pid: u32, _auto_dismiss: bool, _pinned: bool) -> Result<()> {
    Ok(())
}

fn set_popup_pinned(session_owner_pid: u32, pinned: bool, auto_dismiss: bool) -> Result<()> {
    #[cfg(target_os = "linux")]
    if is_hyprland() {
        let script = format!(
            "local policy = altumflow_popup_policy; if not policy or not policy.apply_pin then return false end; policy.pinned = {pinned}; return policy.apply_pin()"
        );
        let apply = || -> Result<bool> {
            let output = std::process::Command::new("hyprctl")
                .args(["repl", &script])
                .output()
                .context("Could not run hyprctl")?;
            Ok(output.status.success() && output.stdout.trim_ascii() == b"true")
        };
        if !apply()? {
            // A compositor configuration reload may have removed the popup policy.
            prepare_popup(session_owner_pid, auto_dismiss, pinned)?;
            if !apply()? {
                bail!("Hyprland did not change the translation popup pin");
            }
        }
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    if is_kde() {
        return block_on(kwin::set_popup_pinned(pinned));
    }
    bail!("This compositor does not support changing the translation popup's stacking order")
}
