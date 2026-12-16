# Target Omarchy and KDE Plasma on Wayland for selection translation

The first release targets Wayland sessions on Omarchy (Hyprland) and KDE Plasma. Shortcut activation and selection capture use separate desktop integrations. Pressing the shortcut submits a new text offer from the Wayland primary selection. Because the offer can outlive the visible highlight, Altumflow reads each offer once per resident session. When no new text is available, the popup opens with an empty source field for manual entry.

## Desktop activation

Run one instance per desktop session. Closing the popup leaves the instance running to handle the next shortcut, and users can choose whether to start it at login. Register the global shortcut through the XDG Desktop Portal where available. A desktop-configured keyboard binding can invoke a command that forwards activation to the same instance when portal registration is unavailable.

## Popup behavior

After the resident instance starts, the popup opens centered on the current screen on its first open. Subsequent opens in the same resident session restore its last used size and absolute window position (when still visible on an active monitor, via Hyprland and KWin desktop integration) without persisting the position to disk. The mouse can move and resize it, and `Esc` closes it. If the desktop needs a window rule to float or center the popup, the user can enable an Altumflow-specific rule during initial setup.

Keep one translation window. Window and Always on Top modes stay open on focus loss. In the default Popup mode on Hyprland, an outside click or an explicit focus switch dismisses the popup. Pointer-follow focus changes leave it visible. On other desktops, loss of focus dismisses the popup. The next selection translation opens or focuses it and replaces its contents. A late result from an earlier request cannot overwrite the current result.
