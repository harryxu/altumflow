# Altumflow

Altumflow is a native Wayland tool for translating text selected in another application. This first prototype exercises selection capture and the translation popup with a simulated backend. It uses no cloud credentials and makes no cloud translation requests.

## Run the prototype

Build with a current Rust toolchain on Linux. The Wayland build needs a Vulkan driver, Wayland, libxkbcommon, and Fontconfig.

```sh
cargo build --release --locked
./target/release/altumflow demo
```

`altumflow serve` starts the resident instance. Use a global shortcut to call `altumflow translate`, using the absolute executable path if it is outside your desktop's search path. Altumflow also attempts to register a **Translate selection** action with the Global Shortcuts portal. Use one binding for the action. Set `ALTUMFLOW_NO_PORTAL=1` when starting the instance if you use a command binding and want to skip portal registration.

The app ID is `io.github.harryxu.Altumflow`. On Omarchy with Hyprland, Altumflow registers its floating rule at runtime before opening the popup. The rule leaves placement to the desktop and lets the popup reopen at its last size. The title bar moves the popup and the lower-right corner resizes it. Altumflow remembers the size until the resident process exits.

On Hyprland, click outside the popup or switch windows with the keyboard to dismiss it. Moving the pointer away leaves it visible. On other desktops, the popup closes when it loses focus. The translation shortcut brings it back with the current selection. Set `ALTUMFLOW_KEEP_POPUP_OPEN=1` when starting the resident instance to keep it visible while switching apps. On Hyprland, the shortcut can focus that existing popup directly.

On other Hyprland setups, you can add an optional popup rule to the Lua configuration:

```lua
hl.window_rule({
    name = "altumflow-popup",
    match = { class = [[^io\.github\.harryxu\.Altumflow$]] },
    float = true,
})
```

On KDE Plasma, an app-specific window rule can set **Initial placement** to **Centered**.

| Action | Shortcut |
| --- | --- |
| Close the popup | `Esc` |
| Paste source text for review | `Ctrl+V` |
| Translate pasted text | `Ctrl+Enter` |
| Copy translated text | `Ctrl+Shift+C` |

`altumflow quit` stops the resident process. Set `ALTUMFLOW_TRACE=1` when starting it to log the time from handling a trigger to starting the popup render. This is a local diagnostic that precedes compositor presentation.

The desktop validation criteria are in [ADR 0003](docs/adr/0003-show-the-popup-before-cloud-translation-completes.md).

An initial release-build check in an isolated Sway Wayland session passed the shortcut, selection, move, resize, reopen, and clipboard workflows. Across 20 warm activations, the sampled shortcut-to-visible-frame P95 was 126.5 ms and background RSS was 76.4 MiB. Validation on Omarchy and KDE Plasma is pending.
