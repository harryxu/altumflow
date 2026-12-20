# Linux Wayland setup

Altumflow runs natively on Wayland with the application ID `io.github.harryxu.Altumflow`.

## Global shortcuts

At startup, Altumflow attempts to register a **Translate selection** action through the XDG Global Shortcuts portal. If you set up your own desktop shortcut instead, bind it to `altumflow translate -s` and use the absolute executable path when the binary is outside your desktop session's `PATH`.

Set `ALTUMFLOW_NO_PORTAL=1` when starting Altumflow to skip portal registration and use only your desktop binding.

## Tray icon

On Omarchy, Altumflow installs its symbolic tray icon into `${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/status` at startup. Omarchy 4.6 colors the icon with the current bar text color across custom bar colors and theme changes. Other Linux desktops and failed icon installs use the outlined bitmap icon.

## Popup behavior and window rules

Drag the empty space to the left of the popup header buttons to move the window, and drag the lower-right corner to resize it. Altumflow remembers the size and position until the resident process exits.

On most desktops, the popup closes when it loses focus, and the translation shortcut brings it back with the current Wayland selection. Set `ALTUMFLOW_KEEP_POPUP_OPEN=1` when starting the resident instance to keep the popup open while switching apps.

Selection translation fills the editable source field and runs when a new Wayland primary selection is available. With no new selection, the field opens empty and focused; selecting the same text again makes it available for translation again.

### Hyprland and Omarchy

On Omarchy with Hyprland, Altumflow registers runtime rules that float the translation popup and hide its compositor title bar. When Hyprland has shadows enabled, the popup keeps its shadow on both floating and tiled workspaces.

Click outside the popup or switch windows with the keyboard to dismiss it; moving the pointer away leaves it open. With `ALTUMFLOW_KEEP_POPUP_OPEN=1`, triggering the shortcut focuses the existing popup directly.

On other Hyprland setups, you can float the popup with an optional Lua rule:

```lua
hl.window_rule({
    name = "altumflow-popup",
    match = { class = [[^io\.github\.harryxu\.Altumflow$]] },
    float = true,
})
```

### KDE Plasma

On KDE Plasma, an app-specific window rule can set **Initial placement** to **Centered**.

## Wayland validation

Desktop latency and activation criteria live in [ADR 0003](adr/0003-show-the-popup-before-cloud-translation-completes.md).

An initial release-build check in an isolated Sway Wayland session passed the shortcut, selection, move, resize, reopen, and clipboard workflows. Across 20 warm activations, the sampled shortcut-to-visible-frame P95 was 126.5 ms and background RSS was 76.4 MiB. Omarchy and KDE Plasma still need the same benchmark pass.
