# macOS Acceptance Checklist

Manual end-to-end verification for Altumflow on macOS (see [ADR 0009](adr/0009-macos-desktop-integration.md)).

## 1. Packaging and launch

- [ ] Build bundle: `scripts/package-macos-app.sh` (or `--debug` for quick iteration).
- [ ] Verify `target/macos/Altumflow.app` shows the icon from `assets/Icon.svg` in Finder.
- [ ] Launch via `open target/macos/Altumflow.app`.
- [ ] Confirm **no Dock icon** appears (`LSUIElement = true`, Accessory App) and the Altumflow menu bar icon appears in the top status bar (auto-adapting to light/dark menu bar).

## 2. Menu bar interactions

- [ ] **Left-click** the menu bar icon → opens the Translation popup directly with an empty source field (does not auto-fill selected text).
- [ ] **Right-click** (or `Control+Left-click`) the menu bar icon → opens the menu with `Open Translation`, `Settings`, `About`, and `Quit`.
- [ ] Click `Settings` → opens and focuses the Settings window.
- [ ] Click `About` → opens Settings on the About panel. Repeat with a Settings search active and confirm the same window comes forward with the search cleared.
- [ ] Click `Quit` → exits cleanly and removes the menu bar icon.

## 3. Global shortcut and Settings recorder

- [ ] Open `Settings → General` and confirm **Global shortcuts → Selection translation** defaults to `⌃ ⌥ T` (`Control+Option+T`) and **Open translation** defaults to unset.
- [ ] Click the recorder pill, press `Esc` → cancels recording without closing Settings.
- [ ] Click the recorder pill, press a new combo (e.g. `Control+Option+D`) → updates immediately, writes `macos.shortcuts.translate_selection` in `~/.config/altumflow/config.yml`, and persists after restart.
- [ ] Record a separate shortcut for **Open translation** (e.g. `Control+Option+O`) → writes `macos.shortcuts.translate`, rejects duplicating the selection shortcut, and pressing it from another app opens the popup with an empty source field without reading the selection.
- [ ] Click `×` to clear the shortcut → stops triggering and remains cleared after restart.
- [ ] Click **Open configuration folder** → opens `~/.config/altumflow` in Finder.

## 4. Selection capture and Accessibility permission

- [ ] Before granting Accessibility permission, press the global shortcut in another app → Altumflow triggers the macOS Accessibility prompt once, opens the Translation popup for manual entry, and displays an actionable permission notice.
- [ ] Grant Accessibility permission to **Altumflow** in `System Settings → Privacy & Security → Accessibility` (macOS lists `Altumflow` directly when launched from `Altumflow.app`).
- [ ] Select text in a native app (Notes / Safari) and press the global shortcut → popup opens with the selected text and translates without modifying the clipboard.
- [ ] Copy sentinel text to the clipboard, then select text in a non-AX app (e.g. Electron / terminal) and press the global shortcut → popup translates the selection and `Cmd+V` still pastes the original sentinel text.
- [ ] Trigger the global shortcut with no selection (or while Altumflow itself is frontmost) → popup opens with an empty source field.

## 5. Translation popup window behavior and shortcuts

- [ ] Confirm the Translation popup keeps native macOS traffic-lights on the top-left and has only **Pin** and **Settings** on the top-right (no redundant close button).
- [ ] Move and resize the popup, close with `Esc` or `Cmd+W`, then reopen in the same resident session → restores the last size and position.
- [ ] Press `Cmd+Shift+C` in the popup → copies the first expanded provider's translation.
- [ ] Press `Cmd+,` in the popup → opens Settings; press `Cmd+W` in Settings → closes Settings.
- [ ] Enable **Pin** → switch to another app or full-screen Space; confirm the popup stays floating on top. Trigger the global shortcut again → focuses the existing popup and replaces its content.
- [ ] Disable **Pin** → click another app; confirm the popup auto-dismisses.
- [ ] With Settings closed, choose **Window**, then **Popup** from the mode dropdown. Confirm the Dock icon disappears, the translation window still accepts typing, and clicking another app dismisses it.
