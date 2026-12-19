## File changes outside the repository

Keep file changes within this repository unless the user explicitly approves the specific changes outside it. Ask before creating, editing, moving, or deleting files outside the repository, including changes made indirectly by commands or tools. Tool permissions and automated approvals do not count as user consent.

## Desktop UI

Use GPUI Kit for desktop UI. When adding or changing controls, use the matching component from `gpui::component` when it supports the required behavior. Compose app-specific layouts and interactions with the GPUI primitives re-exported by `gpui-kit`. [GPUI Kit documentation](https://gpui-kit.com/)

## Translation providers

Keep each translation provider in `src/translation/providers/<provider>/`. Put UI-independent metadata (`TranslationProvider`) and `TranslationBackend` in `mod.rs`, GPUI settings state and panel (`ProviderSettings`, `ProviderPanel`) in `settings.rs`, and provider-specific tests, assets, and native bridges alongside them. Register built-ins in display order in `src/translation/providers/mod.rs`. Keep the shared translation workflow, popup, UI helpers, and settings window provider-agnostic. See [Adding a translation provider](docs/translation.md).

## Speech providers

Keep each speech provider in `src/speech/providers/<provider>/`. Put playback code in `mod.rs`, the `SpeechProviderSettings` implementation and GPUI panel in `settings.rs`, and voices, workers, and native bridges alongside them. Register providers in `src/speech/providers/mod.rs`. Keep the engine in the popup's `SpeechSession`. See [Adding a speech provider](docs/speech.md).

## Release Altumflow

Read `docs/release-altumflow.md` when the user explicitly requests publishing a new Altumflow app version (e.g., "Release v1.2.3").

## Release a Piper worker

Read `docs/release-piper-worker.md` when the user explicitly requests publishing a new Piper Worker version (e.g., "Release Piper Worker version 1.5.6").

## Tests

Always use the repository's `target/tests` build directory for every `cargo test` invocation, including filtered tests and retries. From the repository root, run `CARGO_TARGET_DIR=target/tests cargo test`. From a subdirectory, set `CARGO_TARGET_DIR` to the absolute path of the same directory. This lets manual and automated tests share a build cache separate from `cargo run`.

Write portable tests in Rust and run them with `cargo test`. Use GPUI Kit's headless test support for shared desktop UI behavior. Keep this suite independent of desktop compositors, system clipboards, and other OS-specific services. Use shell scripts only for end-to-end tests that require a specific desktop environment, such as Hyprland window rules or Wayland selection capture.

## Agent skills

### Issue tracker

Issues and specs live in GitHub Issues for `harryxu/altumflow`. Read `docs/agents/issue-tracker.md` when working with tickets.

### Triage labels

This repo uses the default triage labels. Read `docs/agents/triage-labels.md` when triaging an issue or applying a triage label.

### Domain docs

This repo uses a single context. Read `docs/agents/domain.md` before exploring domain terminology or architecture.
