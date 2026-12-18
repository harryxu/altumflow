# Changelog

## [v0.1.0] - 2026-12-19

Initial release of Altumflow.

### Highlights

- **Desktop translation app (Linux Wayland & macOS Apple Silicon)**: Built with GPUI Kit, featuring a resident background process, system tray / menu bar controls, global shortcuts (Wayland Global Shortcuts portal and macOS shortcut recorder), and selection capture (Wayland primary selection and macOS Accessibility API with `Cmd+C` fallback).
- **Flexible translation window**: Editable multiline source input, searchable language selectors with language swap, cached per-provider results, drag-and-drop provider ordering, and switchable window modes (**Popup**, **Window**, and **Always on Top**) with position and size memory.

### Translation Providers

- **Google Translate**: Free mode enabled by default, plus optional Google Cloud Translation API with system keyring credential storage.
- **Bing Translator**: Optional web-endpoint translation provider with no API key required.
- **ECDICT**: Local offline English-Chinese dictionary backend.
- **FreeDict**: Offline dictionary provider with catalog browsing and dictionary import.
- **macOS Translation & Dictionary**: Native Apple Translation framework support and bilingual macOS system Dictionary lookup on macOS.

### Speech Synthesis (TTS)

- **Reusable speech playback**: Integrated playback controls in the translation popup and provider selection in Settings.
- **Local Piper TTS**: Native Piper worker support on Linux (`x86_64`, `aarch64`) and macOS (`arm64`) with downloadable voices, engine management, file cleanup, and in-app runtime updates.
- **Microsoft Edge TTS**: Online neural speech synthesis provider.
- **macOS Speech**: Native macOS speech synthesis with configurable reading speed (default on macOS).

### Settings, Packaging & Updates

- **Settings & theming**: YAML-backed configuration (`config.yml`), System/Light/Dark theme preference, configurable font sizes, launch-at-login toggle, tray icon visibility toggle, and an About panel.
- **Signed app updates & packaging**: Automated Linux AppImage (`x86_64`, `aarch64`) and macOS Apple Silicon `.dmg` packaging with Ed25519-signed `latest.json` update manifests and in-app update checking and downloading.
- **Licensing**: Licensed under GPL-3.0-or-later with bundled third-party notices.
