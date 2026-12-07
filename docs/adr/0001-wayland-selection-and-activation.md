# Target Omarchy and KDE Plasma on Wayland for selection translation

The first release targets Wayland sessions on Omarchy (Hyprland) and KDE Plasma. Shortcut activation and selection capture use separate desktop integrations. Pressing the shortcut submits the text available through the Wayland primary selection. The offer can outlive the visible highlight, so the shortcut may translate an earlier selection. If primary text is unavailable, the popup prompts the user to copy and paste the source text and start the translation explicitly.

## Desktop activation

Run one instance per desktop session. Closing the popup leaves the instance running to handle the next shortcut, and users can choose whether to start it at login. Register the global shortcut through the XDG Desktop Portal where available. A desktop-configured keyboard binding can invoke a command that forwards activation to the same instance when portal registration is unavailable.

## Popup behavior

The popup opens centered on the current screen at its last used size. The mouse can move and resize it, and `Esc` closes it. If the desktop needs a window rule to float or center the popup, the user can enable an Altumflow-specific rule during initial setup.

Keep one popup. On Hyprland, an outside click or an explicit focus switch dismisses the popup. Pointer-follow focus changes leave it visible. On other desktops, loss of focus dismisses the popup. The next selection translation opens or focuses it and replaces its contents. A late result from an earlier request cannot overwrite the current result.
