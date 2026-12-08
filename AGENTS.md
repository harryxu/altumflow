## File changes outside the repository

Keep file changes within this repository unless the user explicitly approves the specific changes outside it. Ask before creating, editing, moving, or deleting files outside the repository, including changes made indirectly by commands or tools. Tool permissions and automated approvals do not count as user consent.

## Desktop UI

Use GPUI Kit for desktop UI. When adding or changing controls, use the matching component from `gpui::component` when it supports the required behavior. Compose app-specific layouts and interactions with the GPUI primitives re-exported by `gpui-kit`. [GPUI Kit documentation](https://gpui-kit.com/)

## Tests

Write portable tests in Rust and run them with `cargo test`. Use GPUI Kit's headless test support for shared desktop UI behavior. Keep this suite independent of desktop compositors, system clipboards, and other OS-specific services. Use shell scripts only for end-to-end tests that require a specific desktop environment, such as Hyprland window rules or Wayland selection capture.

## Agent skills

### Issue tracker

Issues and specs live in GitHub Issues for `harryxu/altumflow`. Read `docs/agents/issue-tracker.md` when working with tickets.

### Triage labels

This repo uses the default triage labels. Read `docs/agents/triage-labels.md` when triaging an issue or applying a triage label.

### Domain docs

This repo uses a single context. Read `docs/agents/domain.md` before exploring domain terminology or architecture.
