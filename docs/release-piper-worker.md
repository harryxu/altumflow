# Release a Piper worker

An explicit request such as "Release Piper Worker version 1.5.6" authorizes the worker version commit and the branch and tag pushes. Examples, dry runs, and requests for instructions do not authorize publication. Run commands from the repository root.

1. Use the requested stable `X.Y.Z` as `VERSION` and set `TAG="piper-v$VERSION"`. Ask if the version is missing or ambiguous.
2. Verify `origin` points to `harryxu/altumflow`, fetch the remote default branch (`BRANCH`), and check local and remote tags. Resolve conflicting tags or an unexpected downgrade with the user. If the requested tag already exists on the remote, report its target commit and stop. Never move or delete a published tag or force-push.
3. Start from the current remote default-branch tip. Preserve unrelated local changes and commits. Use an isolated worktree inside the repository if needed. In `src/speech/providers/piper/worker/`, update only the package version in `Cargo.toml` and the `piper-worker` entry in `Cargo.lock`. Leave the app version, dependency pins, protocol and download metadata unchanged.
4. Run `python3 scripts/piper-release.py validate "$TAG"`, `cargo metadata --locked --no-deps --format-version 1 --manifest-path src/speech/providers/piper/worker/Cargo.toml`, `git diff --check` and `CARGO_TARGET_DIR=target/tests cargo test --locked`. Resolve failures before publishing. Review the diff and commit only the two worker files with `Release Piper worker v$VERSION`. Skip the commit if the version already matches.
5. Push any new version commit with `git push origin "HEAD:refs/heads/$BRANCH"`. If branch protection requires a PR, open a version PR and wait for its merge. Verify the remote default-branch tip (`SHA`) contains the intended worker version and changes.
6. Create an annotated tag with `git tag -a "$TAG" "$SHA" -m "Piper Worker $VERSION"`. Reuse a local tag only if it points to that exact commit. Push only the requested tag with `git push origin "refs/tags/$TAG"`.

**Stop as soon as the tag push succeeds.** Report the version, tag, commit and local test results. [GitHub Actions](../.github/workflows/release-piper.yml) handles building, publishing and updating download metadata. Do not wait for or query GitHub after the push. Report only that the tag was pushed, without claiming publication succeeded.
