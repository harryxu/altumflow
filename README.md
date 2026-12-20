# Altumflow

Altumflow is a desktop app for Linux (Wayland) and macOS (Apple Silicon) that translates selected text from other apps and reads source text aloud. It stays in the system tray or menu bar and combines online translators, offline dictionaries, and local or cloud speech synthesis.

## Install

### macOS (Apple Silicon)

Download the `.dmg` from [GitHub Releases](https://github.com/harryxu/altumflow/releases), open it, and drag `Altumflow.app` to `Applications`.

Official macOS builds use an ad-hoc signature and have no Apple notarization. On the first launch, macOS may block the app and warn that Apple cannot verify `Altumflow.app` for malware. Click **Done** to close the warning without moving the app to Trash, then allow it in one of two ways:

- Open **System Settings > Privacy & Security**, scroll to **Security**, and click **Open Anyway** beside the notice for `Altumflow.app`.
- Remove the quarantine attribute in Terminal, then open Altumflow from `Applications`:

  ```sh
  xattr -dr com.apple.quarantine /Applications/Altumflow.app
  ```

After you install a newer release, macOS may block launch or ask for Accessibility permission again because ad-hoc signatures change with each build.

### Linux (Wayland)

Download the `x86_64` or `aarch64` `.AppImage` from [GitHub Releases](https://github.com/harryxu/altumflow/releases), make it executable (`chmod +x Altumflow-*.AppImage`), and run it.

To build from source on Linux or macOS, run `cargo build --release --locked` (see [Building and development](docs/development.md) for system dependencies).

## Usage

On macOS, Altumflow runs in the top menu bar. Select text in another app and press `Control+Option+T` to translate it (grant Accessibility permission in **System Settings > Privacy & Security > Accessibility** when prompted). Left-click the menu bar icon to open an empty translation window, or right-click it for **Settings** and **Quit**. You can change shortcuts in **Settings > General**.

On Linux, Altumflow registers a **Translate selection** shortcut through the XDG Global Shortcuts portal, or you can bind a desktop shortcut to `altumflow translate -s`. See [Linux Wayland setup](docs/linux-desktop.md) for Hyprland, Omarchy, and KDE Plasma window rules.

### Command-line usage

| Command | What it does |
| --- | --- |
| `altumflow translate` | Opens the popup with an empty source field for manual input. |
| `altumflow translate -s` | Opens the popup and translates the current selection, if available. |
| `altumflow serve` | Starts the resident process without opening the popup. Running `altumflow` with no arguments does the same thing. |
| `altumflow quit` | Stops the resident process. |
| `altumflow --help` | Prints command-line help. |

### Translation window

Choose a source language or **Auto detect**, and pick a target language from English, Chinese, Japanese, Korean, French, or German (Chinese is the default). Each enabled provider shows its own collapsible result card, and both the source field and each completed translation have a Copy button.

- Edit the source text and press `Enter` to submit your changes to expanded providers.
- Click the speaker icon beside Copy to hear the source text read aloud, or click **Stop** to interrupt playback.
- Click the pin button to keep the window open, or click the arrow beside it to choose **Popup** (closes when it loses focus), **Window** (stays open at normal window level, showing in the macOS Dock and `Cmd+Tab`), or **Always on Top**. Switching modes preserves your text, translations, and window position, and Altumflow remembers your choice across launches.

| Action | Shortcut |
| --- | --- |
| Close the popup | `Esc` |
| Translate the source field | `Enter` |
| Insert a line break | `Shift+Enter` |
| Paste into the source field | `Ctrl+V` / `Cmd+V` |
| Copy the first available translation | `Ctrl+Shift+C` / `Cmd+Shift+C` |

### Providers and settings

Click the gear icon in the translation window to open **Settings**.

Built-in translation providers include Google Translate (free mode enabled by default, with an optional Google Cloud API key), Bing Translator, offline ECDICT and FreeDict dictionaries, and Apple Translation and macOS Dictionary on macOS. For speech playback, Altumflow includes macOS Speech (default on macOS), local Piper voices on Linux and macOS, and Microsoft Edge TTS.

See [Configuration and providers](docs/configuration.md) for API keys, offline dictionary imports, and Piper voice downloads.

### App updates

Choose **Check for Updates…** in the tray or menu bar menu, or open **Settings > About**. Official releases check daily and download updates only when you click **Download Update**. Linux AppImage users can restart to apply an update; on Apple Silicon, open the downloaded disk image, quit Altumflow, and drag the new app to `Applications`. See [App updates and release signing](docs/updates.md) for details.

## Documentation

- [Configuration and providers](docs/configuration.md)
- [Linux Wayland setup](docs/linux-desktop.md)
- [App updates and release signing](docs/updates.md)
- [Building and development](docs/development.md)
- [Adding a translation provider](docs/translation.md)
- [Adding a speech provider](docs/speech.md)

## License

Altumflow and its Piper worker are licensed under the [GNU General Public License, version 3 or later](LICENSE) (`GPL-3.0-or-later`). See [NOTICE](NOTICE) for copyright and warranty information.

Third-party dependencies, assets, dictionaries, and voice models retain their own licenses.
