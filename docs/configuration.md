# Configuration and providers

## Settings and config file

Click the gear icon in the translation window to open **Settings**. In **General**, you can change the UI theme, the font size for source and translated text, launch-at-login behavior, tray icon visibility, and macOS global shortcuts. Changes apply right away and are saved for the next launch.

Click **Open configuration folder** in **General** to locate `config.yml`. The file stores font size and theme preferences under `appearance`, translation provider settings under `translators`, and speech settings under `speech`.

In the translation window, each provider section restores its last expanded or collapsed state across restarts, and reopening a collapsed section shows its cached translation when one is available. Editing the source text leaves existing translations visible until you press `Enter` to submit your edits to the expanded providers. Language choices last for the current resident session. Altumflow honors an existing `popup.pinned` setting in `config.yml` until you pick a window mode from the pin menu.

## Translation providers

Drag provider headers in the translation window to reorder them. Altumflow saves your order and enables or disables each provider independently in **Settings**.

### Google Translate

Select **Google Translate** in the Settings sidebar. Turn off **Enable Google Translate** to hide its results and stop sending new requests while keeping your selected mode and any saved Cloud credentials.

- **Free Google Translate API** is the default. It uses an unofficial Google Translate endpoint and needs no Google Cloud project or API key.
- **Google Cloud Translation API** is optional. Follow the links in the panel to enable Cloud Translation and create an API key, then paste and save the key. The system keyring stores the key when available; if no keyring is available, the key lasts for the current session.

Both modes require `curl`.

### Bing Translator

Select **Bing Translator** in the Settings sidebar and turn on **Enable Bing Translator**. Bing starts disabled, queries the Bing Translator web endpoint through `curl`, and needs no API key.

### Offline dictionaries and macOS providers

Select **ECDICT** or **FreeDict** in Settings to import or download local dictionaries for offline lookup. On macOS, Altumflow also registers **macOS Translation** (using Apple's Translation framework and offline language packs) and **macOS Dictionary** (using bilingual macOS system dictionaries).

To add a custom backend, see [Adding a translation provider](translation.md).

## Read aloud and speech providers

Type or select text in the source field and click the speaker button beside Copy to listen. You can play audio before pressing `Enter` to translate. Click **Stop** to interrupt playback. Closing the translation window releases its speech session. Select **None** in **Settings > Speech** to turn speech off.

### macOS Speech

On macOS, **macOS Speech** is enabled by default and synthesizes audio locally with `AVSpeechSynthesizer`. In **Settings > Speech**, choose **Slow**, **Normal**, or **Fast**. Pick an explicit source language to override automatic detection, especially for short words and characters shared by Chinese and Japanese. If a voice is missing, [add it in macOS Accessibility settings](https://support.apple.com/guide/mac-help/mchlp2290/mac).

### Microsoft Edge TTS

Select **Edge TTS** in **Settings > Speech** to use Microsoft's online neural voices.

### Piper on Linux and macOS

Altumflow includes Piper in both debug and release builds on Linux and macOS. [Windows support](speech.md#piper-platform-support) would require changes to how Altumflow communicates with Piper.

1. Install `curl`. The native Rust worker supports Linux `x86_64` and `aarch64` with ALSA, and macOS `aarch64` (macOS 14 or later) with Core Audio. On Intel Macs and other Linux architectures, install [uv](https://docs.astral.sh/uv/getting-started/installation/) as well; those Linux builds also require PortAudio.
2. Open **Settings > Speech** and select **Piper**.
3. Under **Voices**, click **Download** beside each source language you want to hear. If the engine is missing, Altumflow installs it before downloading the selected voice. Supported builds use the [native runtime](speech.md#piper-platform-support), while other platforms use a dedicated Python 3.11 environment. Click a voice name to open its [model card](https://huggingface.co/rhasspy/piper-voices) and check the license. Each model and configuration takes about 63 to 77 MB. With the native worker, Japanese also downloads a 33 MB archive for the OpenJTalk dictionary; download Japanese again if you upgraded from Python.
4. In the translation window, choose the source language and click **Read aloud**. You can disconnect from the network after setup, since Piper processes text locally.

Piper includes Lessac for English, Huayan for Chinese, Hi-Fi Captain for Japanese, KSS for Korean, SIWIS for French, and Thorsten for German. **Auto detect** inspects the writing system and common words, so it can miss short French or German phrases and treats Han characters alone as Chinese. Choose the source language explicitly to override a guess.

Altumflow checks downloaded files against their SHA-256 hashes before installing them under `$XDG_DATA_HOME/altumflow/piper` (default `~/.local/share/altumflow/piper`). The first reading starts a local worker process, and replaying in the same language reuses the loaded voice. Stopping mid-reading, switching voices, or closing the popup stops the worker while leaving downloaded voices on disk.

With the native worker, opening **Settings > Speech** with Piper selected compares your installed worker offline against the version bundled in Altumflow's download metadata. Compatible older workers keep working. Expand **Piper engine** below **Voices** to check the version or manage the installation. Click **Update** to install the recommended version, or **Repair** if files are missing. Updating keeps your voices and dictionaries. To remove all local Piper data, click **Delete all Piper files…** below the engine controls and confirm; this stops playback and deletes the engine, voices, dictionaries, and cached files without changing your selected speech provider.

Debug builds also include silent mock providers. See [Adding a speech provider](speech.md) for a step-by-step tutorial.
