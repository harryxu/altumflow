## File changes outside the repository

Keep file changes within this repository unless the user explicitly approves the specific changes outside it. Ask before creating, editing, moving, or deleting files outside the repository, including changes made indirectly by commands or tools. Tool permissions and automated approvals do not count as user consent.

## Desktop UI

Use GPUI Kit for desktop UI. When adding or changing controls, use the matching component from `gpui::component` when it supports the required behavior. Compose app-specific layouts and interactions with the GPUI primitives re-exported by `gpui-kit`. [GPUI Kit documentation](https://gpui-kit.com/)

## Translation providers

Keep each translation provider in `src/translation/providers/<provider>/`. Put UI-independent metadata (`TranslationProvider`) and `TranslationBackend` in `mod.rs`, GPUI settings state and panel (`ProviderSettings`, `ProviderPanel`) in `settings.rs`, and provider-specific tests, assets, and native bridges alongside them. Register built-ins in display order in `src/translation/providers/mod.rs`. Keep the shared translation workflow, popup, UI helpers, and settings window provider-agnostic. See [Adding a translation provider](docs/translation.md).

## Speech providers

Keep each speech provider in `src/speech/providers/<provider>/`. Put playback code in `mod.rs`, the `SpeechProviderSettings` implementation and GPUI panel in `settings.rs`, and voices, workers, and native bridges alongside them. Register providers in `src/speech/providers/mod.rs`. Keep the engine in the popup's `SpeechSession`. See [Adding a speech provider](docs/speech.md).

## Release Altumflow

An explicit request such as "Release v1.2.3" authorizes the release commit, branch and tag pushes, and GitHub release creation. Examples, dry runs, and requests for instructions do not authorize publication. Run commands from the repository root.

1. Use the requested stable `X.Y.Z` as `VERSION` and set `TAG="v$VERSION"`. Ask if the version is missing or ambiguous.
2. Verify `origin` points to `harryxu/altumflow`, fetch the remote default branch (`BRANCH`) and tags, and inspect local and remote `v[0-9]*.[0-9]*.[0-9]*` tags. Resolve conflicting tags or an unexpected downgrade with the user. If `$TAG` already exists on the remote, report its target commit and stop. Never move or delete a published tag or force-push.
3. Start from the current remote default-branch tip, preserving unrelated local changes and commits (use an isolated worktree inside the repository if needed).
4. Summarize commits between the previous `v[0-9]*.[0-9]*.[0-9]*` tag (or the initial commit if none exists) and `HEAD` into a dated `v$VERSION` changelog entry, and prepend it to `CHANGELOG.md` (creating the file if absent).
5. Update only the root package version in `Cargo.toml` and the `altumflow` entry in `Cargo.lock` to `$VERSION`.
6. Run `python3 scripts/app-release.py "$TAG"`, `cargo metadata --locked --no-deps --format-version 1`, `git diff --check`, and `CARGO_TARGET_DIR=target/tests cargo test --locked`. Resolve failures before publishing. Review the diff and commit only `CHANGELOG.md`, `Cargo.toml`, and `Cargo.lock` with `Release v$VERSION`.
7. Push the release commit with `git push origin "HEAD:refs/heads/$BRANCH"`. If branch protection requires a PR, open a release PR and wait for its merge. Verify the remote default-branch tip (`SHA`) contains the release commit.
8. Create an annotated tag with `git tag -a "$TAG" "$SHA" -m "Altumflow $VERSION"` (reusing a local tag only if it points to `$SHA`) and push only the requested tag with `git push origin "refs/tags/$TAG"`.
9. Publish the GitHub release with `gh release create "$TAG" --verify-tag --latest --title "Altumflow $VERSION" --notes-file <notes-file>`, where `<notes-file>` contains the `v$VERSION` changelog body from `CHANGELOG.md`. If a GitHub release for `$TAG` already exists, report it and stop.

**Stop as soon as the GitHub release is created.** Report the version, tag, commit, release URL, and local test results. [GitHub Actions](.github/workflows/release.yml) builds the packages, signs `latest.json`, and attaches assets to the release (see [Altumflow updates](docs/updates.md)). Do not wait for or query GitHub Actions after creating the release.

## Release a Piper worker

An explicit request such as "Release Piper Worker version 1.5.6" authorizes the worker version commit and the branch and tag pushes. Examples, dry runs, and requests for instructions do not authorize publication. Run commands from the repository root.

1. Use the requested stable `X.Y.Z` as `VERSION` and set `TAG="piper-v$VERSION"`. Ask if the version is missing or ambiguous.
2. Verify `origin` points to `harryxu/altumflow`, fetch the remote default branch (`BRANCH`), and check local and remote tags. Resolve conflicting tags or an unexpected downgrade with the user. If the requested tag already exists on the remote, report its target commit and stop. Never move or delete a published tag or force-push.
3. Start from the current remote default-branch tip. Preserve unrelated local changes and commits. Use an isolated worktree inside the repository if needed. In `src/speech/providers/piper/worker/`, update only the package version in `Cargo.toml` and the `piper-worker` entry in `Cargo.lock`. Leave the app version, dependency pins, protocol and download metadata unchanged.
4. Run `python3 scripts/piper-release.py validate "$TAG"`, `cargo metadata --locked --no-deps --format-version 1 --manifest-path src/speech/providers/piper/worker/Cargo.toml`, `git diff --check` and `CARGO_TARGET_DIR=target/tests cargo test --locked`. Resolve failures before publishing. Review the diff and commit only the two worker files with `Release Piper worker v$VERSION`. Skip the commit if the version already matches.
5. Push any new version commit with `git push origin "HEAD:refs/heads/$BRANCH"`. If branch protection requires a PR, open a version PR and wait for its merge. Verify the remote default-branch tip (`SHA`) contains the intended worker version and changes.
6. Create an annotated tag with `git tag -a "$TAG" "$SHA" -m "Piper Worker $VERSION"`. Reuse a local tag only if it points to that exact commit. Push only the requested tag with `git push origin "refs/tags/$TAG"`.

**Stop as soon as the tag push succeeds.** Report the version, tag, commit and local test results. [GitHub Actions](.github/workflows/release-piper.yml) handles building, publishing and updating download metadata. Do not wait for or query GitHub after the push. Report only that the tag was pushed, without claiming publication succeeded.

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
