# Altumflow updates

## Check for updates

Use **Check for Updates…** in the tray menu or open **Settings → About**.
Release builds with an embedded key check GitHub in the background starting
30 seconds after launch, then once a day. Failed checks retry on the next
hourly tick. Turn off **Automatically check for updates** to use manual checks
only. **Skip This Version** hides the reminder for that release. Manual checks
still show skipped versions.

A dot in the tray menu and beside **About** indicates an available update.
**Release Notes** opens the version on GitHub. Choose **Download Update** to
save the verified package in `~/Downloads`. Downloads require `curl` and
continue when you close Settings. Use **Cancel** to stop a transfer.

- **Linux AppImage** — Choose **Restart and Update**. Altumflow stages the new
  file beside the running AppImage, verifies it again, backs up the original
  as `<path>.<old-version>.bak`, and atomically replaces it. The original
  instance releases its lock before launching the replacement. A spawn
  failure restores the backup. If the new process starts but fails later,
  restore the backup manually. Use **Show in Folder** for manual installation
  if the directory is read-only or does not support hard links.
- **Apple Silicon** — Choose **Open Disk Image**, quit Altumflow from the menu
  bar, and drag the new app to Applications. Reopen Altumflow. The app has
  a local ad-hoc signature and no Apple notarization. macOS may block launch
  or request Accessibility permission again.
- **Source builds and distribution packages** — Build without the update
  public key. These builds can check versions and link to release notes.
  Use the original build or package manager to install updates.

## Configure release signing once

In **Settings → Environments**, create the `release` environment. Choose
**Selected branches and tags** and add a **Tag** rule for `v*`. Leave
required reviewers and the wait timer off for unattended releases.

Store the unencrypted Ed25519 PEM as the **environment secret**
`ALTUMFLOW_UPDATE_PRIVATE_KEY` under `release`. When migrating, use the
existing signing key. Remove any repository-level copy after confirming
the environment secret is in place. Keep a secure backup outside the
checkout. Never commit the key or print it in CI logs.

For a new signing key, use OpenSSL 3 or later, an authenticated GitHub CLI
and a new, secure backup path in `KEY_PATH`. Run from the repository root.

```sh
(
  set -eu
  umask 077
  set -C
  openssl genpkey -algorithm ED25519 > "${KEY_PATH:?Choose a new private key path}"
  gh secret set ALTUMFLOW_UPDATE_PRIVATE_KEY --env release < "$KEY_PATH"
)
```

Keep the same key for subsequent releases. Installed versions reject manifests
signed by another key. Losing it requires a manual upgrade or a planned key
migration. This key authenticates Altumflow updates independently of Apple
code signing.

## Release a stable version

1. Update the root package version in `Cargo.toml` and `Cargo.lock`. Commit
   the changes and make sure the desired commit is on GitHub.
2. Optionally run **Actions → Release Altumflow → Run workflow** on that
   revision. This tests all three builds, uploads test packages as workflow
   artifacts, and validates the manifest without entering the release environment
   or publishing a release. These packages have no embedded update key.
3. Push a stable `vX.Y.Z` tag matching the root package version. The workflow
   creates a GitHub Release with generated notes and marks it Latest. You
   can also publish a matching stable release in the GitHub UI and let the
   workflow attach the files to it. Use the tag push for repositories with
   immutable releases so assets can be attached before publication.

The [release workflow](../.github/workflows/release.yml) uses native runners
for Linux x86_64, Linux aarch64 and macOS arm64. It derives the raw public
key from the secret, passes only its hex encoding to the builds as
`ALTUMFLOW_UPDATE_PUBLIC_KEY`, and signs the exact bytes of `latest.json`
after all three builds pass. The release includes two AppImages, one DMG,
`SHA256SUMS`, `latest.json` and its detached `latest.json.sig`. Keep the main
app stable release marked Latest. Piper has its own release workflow.

Clients fetch the [latest release assets](https://docs.github.com/en/repositories/releasing-projects-on-github/linking-to-releases)
over HTTPS, check the manifest signature, compare stable semantic versions
and select a package for their OS and architecture. Package URLs use the
specific tag, never a floating link. File size and SHA-256 must match before
the download is made available.
