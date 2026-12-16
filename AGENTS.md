## File changes outside the repository

Keep file changes within this repository unless the user explicitly approves the specific changes outside it. Ask before creating, editing, moving, or deleting files outside the repository, including changes made indirectly by commands or tools. Tool permissions and automated approvals do not count as user consent.

## Desktop UI

Use GPUI Kit for desktop UI. When adding or changing controls, use the matching component from `gpui::component` when it supports the required behavior. Compose app-specific layouts and interactions with the GPUI primitives re-exported by `gpui-kit`. [GPUI Kit documentation](https://gpui-kit.com/)

## Translation providers

Keep each translation provider in `src/translation/providers/<provider>/`. Put UI-independent metadata (`TranslationProvider`) and `TranslationBackend` in `mod.rs`, GPUI settings state and panel (`ProviderSettings`, `ProviderPanel`) in `settings.rs`, and provider-specific tests, assets, and native bridges alongside them. Register built-ins in display order in `src/translation/providers/mod.rs`. Keep the shared translation workflow, popup, UI helpers, and settings window provider-agnostic. See [Adding a translation provider](docs/translation.md).

## Speech providers

Keep each speech provider in `src/speech/providers/<provider>/`. Put playback code in `mod.rs`, the `SpeechProviderSettings` implementation and GPUI panel in `settings.rs`, and voices, workers, and native bridges alongside them. Register providers in `src/speech/providers/mod.rs`. Keep the engine in the popup's `SpeechSession`. See [Adding a speech provider](docs/speech.md).

## Release a Piper worker

An explicit request such as "Release Piper Worker version 1.5.6" authorizes the worker version commit, push to the default branch, tag creation and push, GitHub Release, and the workflow's automated metadata commit to the default branch. Carry the release through verification without asking for routine confirmation. Examples, dry runs, and requests for instructions do not authorize publication. The release workflow owns the download metadata. Do not edit it locally or open an adoption PR.

Follow [ADR 0010](docs/adr/0010-piper-worker-releases.md), the [release guide](docs/speech.md#release-a-native-worker), and [release-piper.yml](.github/workflows/release-piper.yml). Run commands from the repository root.

1. Extract the requested stable `X.Y.Z` as `VERSION` and set `TAG="piper-v$VERSION"`. For example, `1.5.6` maps to `piper-v1.5.6`. Ask if the version is missing or ambiguous. Never infer it from the app or upstream Piper version.
2. Verify that `origin` points to `harryxu/altumflow`, check Git and GitHub authentication, and discover the remote default branch (`BRANCH`). Fetch it and check local and remote tags, existing releases and workflow runs for the exact tag. If already published, verify and report it. If already pushed, resume tracking that run. Never move or delete a published tag, overwrite assets, or force-push. Resolve conflicting tags or an unexpected downgrade with the user.
3. Start from the current remote default-branch tip. Preserve unrelated local changes and commits. Use an isolated worktree inside the repository if needed. In `src/speech/providers/piper/worker/`, update only the package version in `Cargo.toml` and the `piper-worker` entry in `Cargo.lock`. Leave the app version, dependency pins, protocol and download metadata unchanged.
4. Run `python3 scripts/piper-release.py validate "$TAG"`, `cargo metadata --locked --no-deps --format-version 1 --manifest-path src/speech/providers/piper/worker/Cargo.toml`, `git diff --check` and `CARGO_TARGET_DIR=target/tests cargo test --locked`. Resolve failures before publishing. Review the diff and commit only the two worker files with `Release Piper worker v$VERSION`. Skip the commit if the version already matches.
5. Push the version commit to the default branch with `git push origin "HEAD:refs/heads/$BRANCH"`. If branch protection requires a PR, open a version PR and wait for its merge before tagging the verified merged commit. Confirm the remote tip matches the intended release commit and validate the version there. Create an annotated tag on that exact SHA with `git tag -a "$TAG" "$SHA" -m "Piper Worker $VERSION"` and push only that tag with `git push origin "refs/tags/$TAG"`. Reuse an existing local tag only after verifying its target. The tag push triggers publication. Manual workflow dispatch only validates the build.
6. Find the `release-piper.yml` push run matching both tag and commit. Monitor through completion with `gh run watch "$RUN_ID" --exit-status` or equivalent. Verify the published release contains the Linux x86_64, Linux arm64 and macOS arm64 ZIPs, source archive, `manifest.json` and `SHA256SUMS`. Verify the workflow commit on the remote default branch changes only `package.rs`, `package_linux_arm64.rs` and `package_macos.rs` and matches the published manifest. If the job reports no changes, verify the existing files instead.
7. Report the version, tag, commit, test results, and links to the run, release and metadata commit. On failure inspect the failed job logs and retry only safe, transient failures. If publication succeeded but adoption failed, preserve the release and rerun only the failed `adopt` job after resolving the cause. Never bypass branch protection or retry a stale tag against a different worker version. State any remaining blocker and whether the release is already public.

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
