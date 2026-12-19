# Altumflow

Altumflow is a native Wayland tool for translating text selected in another application.

## Run Altumflow

Build with a current Rust toolchain on Linux. Altumflow uses [GPUI Kit](https://gpui-kit.com/) with its Wayland backend. The build needs a Vulkan driver, Wayland, libxkbcommon, and Fontconfig.

```sh
cargo build --release --locked
./target/release/altumflow translate
```

### Install on macOS

Download the Apple Silicon `.dmg` from the GitHub Releases page, open it, and drag `Altumflow.app` to `Applications`.

Official macOS builds use an ad-hoc signature and have no Apple notarization. On the first launch, macOS may block the app and warn that Apple cannot verify `Altumflow.app` for malware. Click **Done** to close the warning without moving the app to Trash, then allow it in one of two ways:

- Open **System Settings > Privacy & Security**, scroll to **Security**, and click **Open Anyway** beside the notice for `Altumflow.app`.
- Remove the quarantine attribute in Terminal, then open Altumflow from `Applications`:

  ```sh
  xattr -dr com.apple.quarantine /Applications/Altumflow.app
  ```

After you install a newer release, macOS may block launch or ask for Accessibility permission again because ad-hoc signatures change with each build.

### Command-line usage

| Command | What it does |
| --- | --- |
| `altumflow translate` | Opens the popup with an empty source field for manual input. |
| `altumflow translate -s` | Opens the popup and fills the source field with the current Wayland selection, if available. |
| `altumflow serve` | Starts the resident process without opening the popup. Running `altumflow` with no arguments does the same thing. |
| `altumflow quit` | Stops the resident process. |
| `altumflow --help` | Prints command-line help. |

Use `./target/release/altumflow` if you built from source and the binary is outside your shell's search path.

Altumflow attempts to register a **Translate selection** action through the Global Shortcuts portal. If you set up your own desktop shortcut, bind it to `altumflow translate -s` and use the absolute path if needed. Set `ALTUMFLOW_NO_PORTAL=1` when starting Altumflow to skip portal registration and use only the desktop binding.

### Translation window modes

Use the arrow beside the pin button to choose a mode. Switching modes keeps the current text, translations and window position.

- **Popup** closes when it loses focus. This is the default.
- **Window** stays open at the normal window level. On macOS, Altumflow appears in the Dock and the Cmd+Tab switcher while this window or Settings is open.
- **Always on Top** keeps the translation window above other windows on supported desktops.

Click the main button to pin the window. Click it again to return to the previous mode. Altumflow remembers both choices across launches. Existing `popup.pinned` preferences are honored until you choose a mode.

### Tray icon

On Omarchy, Altumflow installs its symbolic tray icon into
`${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/status` at startup.
Omarchy 4.6's tray colors the icon with the current bar text color, including
custom bar colors and theme changes. Other Linux desktops and failed icon
installs use the outlined bitmap icon.

### Popup behavior

The app ID is `io.github.harryxu.Altumflow`. On Omarchy with Hyprland, Altumflow registers runtime rules that float the translation popup and hide its compositor title bar. When Hyprland has shadows enabled, the popup keeps its shadow on both floating and tiled workspaces. Drag the empty space to the left of the popup buttons to move it. Drag the lower-right corner to resize it. Altumflow remembers the size until the resident process exits.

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

Selection translation fills the editable source field and translates it when a new Wayland selection is available. With no new selection, the field is empty and focused. Selecting the same text again makes it available for translation again. Choose a source language or **Auto detect**, and select a target from English, Chinese, Japanese, Korean, French, and German. The target defaults to Chinese. The popup shows a result section for each configured provider. Editing the source text leaves existing translations visible. Press Enter to submit your edits to the expanded providers. Reopening a provider section displays its cached translation when available. Language choices last for the resident session. Each provider section restores its last expanded or collapsed state across restarts.

## App updates

Choose **Check for Updates…** in the tray menu or go to **Settings → About**.
Official releases check daily and download only when you choose **Download Update**.
Linux AppImage users can restart to apply an update. On Apple Silicon, open the
downloaded disk image, quit Altumflow, and drag the app to Applications.
See [App updates and release signing](docs/updates.md) for details.

## Settings

Click the gear in the translation popup to open Settings. In **General**, choose a font size for the source text and translated text. The change applies immediately and is saved for the next launch. Use **Open configuration folder** to find `config.yml`. The file groups font size under `appearance` and provider preferences under `translators`.

For a working offline example, see [Adding a translation provider](docs/translation.md).

### Google Translate

Select **Google Translate** in the Settings sidebar. Turn off **Enable Google Translate** to hide its results and stop sending new requests. The app keeps the selected mode and any saved Cloud credentials.

- **Free Google Translate API** is the default. It uses an unofficial Google Translate endpoint and requires no Google Cloud project or API key.
- **Google Cloud Translation API** is optional. Follow the links to enable Cloud Translation and create an API key, then paste and save the key. The system keyring stores the key when available. If the keyring is unavailable, the key lasts for the current session.

Both modes require `curl`.

### Bing Translator

Select **Bing Translator** in the Settings sidebar and turn on **Enable Bing Translator**. Bing is off by default. It uses the Bing Translator web endpoint through `curl` and requires no API key.

| Action | Shortcut |
| --- | --- |
| Close the popup | `Esc` |
| Paste into the source field | `Ctrl+V` |
| Translate the source field | `Enter` |
| Insert a line break | `Shift+Enter` |
| Copy the first available translation | `Ctrl+Shift+C` |

The source field and each completed translation have a Copy button below their text.

### Read aloud

On macOS, **macOS Speech** is enabled by default. In **Settings > Speech**, choose **Slow**, **Normal**, or **Fast**. Select **None** in the provider menu to turn speech off. Type a word or sentence in the source field and click the speaker beside Copy. You can listen before pressing Enter. Click **Stop** to interrupt playback.

macOS Speech uses `AVSpeechSynthesizer` locally. Choose a source language to override automatic detection, especially for short words and characters shared by Chinese and Japanese. If a voice is missing, [add it in macOS Accessibility settings](https://support.apple.com/guide/mac-help/mchlp2290/mac). Closing the popup releases its speech session.

#### Piper on Linux and macOS

Altumflow includes Piper in both debug and release builds on Linux and macOS. [Windows support](docs/speech.md#piper-platform-support) would require changes to how Altumflow communicates with Piper.

1. Install `curl`. The native Rust worker supports Linux x86_64 and aarch64 with ALSA, and macOS aarch64 with Core Audio. The current native Mac package requires macOS 14 or later. On Intel Macs and other Linux architectures, install [uv](https://docs.astral.sh/uv/getting-started/installation/) as well. Those Linux builds also require PortAudio.
2. Open **Settings > Speech** and select **Piper**.
3. Under **Voices**, click **Download** beside each source language you want to hear. If the engine is missing, Altumflow installs it before downloading the selected voice. Supported builds use the [native runtime](docs/speech.md#piper-platform-support). Other platforms use a dedicated Python 3.11 environment. Click a voice name to open its [model card](https://huggingface.co/rhasspy/piper-voices) and check the license. Each model and configuration uses about 63–77 MB. With the native worker, Japanese also downloads a 33 MB archive for the OpenJTalk dictionary. Download Japanese again if upgrading from Python.
4. In the translation popup, choose the source language and click **Read aloud**. You can disconnect from the network after setup. Piper processes the text locally.

With the native worker, opening **Settings > Speech** with Piper selected compares your installed worker with the version bundled in Altumflow's download information. This check works offline. Compatible older workers keep working. Expand **Piper engine** below **Voices** to check the version or manage the installation. Click **Update** to install the recommended version, or **Repair** if files are missing. Updating preserves voices and dictionaries. To remove all local Piper data, click **Delete all Piper files…** below the engine controls and confirm. This stops playback and removes the engine, voices, dictionaries and cached files without changing your speech provider selection.

Piper offers Lessac for English, Huayan for Chinese, Hi-Fi Captain for Japanese, KSS for Korean, SIWIS for French, and Thorsten for German. **Auto detect** uses the writing system and common words. It can miss short French or German phrases and treats Han characters alone as Chinese. Choose the source language explicitly to override a guess.

Altumflow checks both files against their SHA-256 hashes before installing them under `$XDG_DATA_HOME/altumflow/piper` (default `~/.local/share/altumflow/piper`). The first reading starts a local process. Replaying in the same language reuses the loaded voice. Stopping mid-reading, switching voices, or closing the popup releases the process. Downloaded voices stay on disk.

Debug builds also include silent mock providers. See [Adding a speech provider](docs/speech.md) for a step-by-step tutorial.

Set `ALTUMFLOW_TRACE=1` when starting Altumflow to log the time from handling a trigger to starting the popup render. This is a local diagnostic that precedes compositor presentation.

The desktop validation criteria are in [ADR 0003](docs/adr/0003-show-the-popup-before-cloud-translation-completes.md).

An initial release-build check in an isolated Sway Wayland session passed the shortcut, selection, move, resize, reopen, and clipboard workflows. Across 20 warm activations, the sampled shortcut-to-visible-frame P95 was 126.5 ms and background RSS was 76.4 MiB. Validation on Omarchy and KDE Plasma is pending.

## Inspect release binary size

Run `python3 scripts/binary-size.py` from the repository root. It uses Python 3.9+ and the normal Rust build tools to relink the release executable with a temporary linker map. Open `target/binary-size.html` directly in a browser. The report works offline and includes a searchable treemap, section breakdowns and a sortable table. The matching JSON snapshot is saved beside it.

To compare two builds, keep the first snapshot and give the new report a different name.

```sh
python3 scripts/binary-size.py --compare target/binary-size.json -o target/changes.html
```

For an existing build, pass `--binary PATH --map PATH` with the executable and map from the same link. Supported formats are 64-bit Mach-O with Apple's linker and little-endian ELF64 with LLD or GNU ld. Compare builds for the same platform and architecture. The total is the executable's file size. Per-crate figures are estimates because LTO can move or merge code. Crates with the same name share one entry.

## License

Altumflow and its Piper worker are licensed under the [GNU General Public License, version 3 or later](LICENSE) (`GPL-3.0-or-later`). See [NOTICE](NOTICE) for copyright and warranty information.

Third-party dependencies, assets, dictionaries and voice models retain their own licenses.
