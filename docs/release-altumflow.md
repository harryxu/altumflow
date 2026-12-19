# Release Altumflow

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

**Stop as soon as the GitHub release is created.** Report the version, tag, commit, release URL, and local test results. [GitHub Actions](../.github/workflows/release.yml) builds the packages, signs `latest.json`, and attaches assets to the release (see [Altumflow updates](updates.md)). Do not wait for or query GitHub Actions after creating the release.
