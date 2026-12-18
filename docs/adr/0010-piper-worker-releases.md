# Pin Piper dependencies and release the worker independently

Status: Accepted.

Previously, each platform resolved upstream releases at build time and used a
separate release tag derived from its ZIP digest. We now review dependency
changes independently, publish one worker release for all three targets and
automatically pin its verified assets for the next Altumflow build.

## Update dependencies through pull requests

Commit upstream revisions and archive SHA-256 hashes in
`scripts/piper-dependencies.toml`. All three builds must use the same
revisions, with separate hashes for the Linux x86_64, Linux arm64 and macOS arm64 ONNX Runtime
archives. Packaging must fail on a missing or mismatched hash. Pinning these
inputs alone does not guarantee byte-identical builds.

Run `update-piper-dependencies.yml` daily at 00:17 UTC and on manual dispatch.
Check stable releases of Piper, eSpeak NG, and ONNX Runtime. Prefer the OpenJTalk
commit specified by the selected Piper release. Use a project script to resolve
these related revisions and verify all three ONNX Runtime assets against upstream
digests. Flag changed hashes for unchanged revisions for investigation.

If revisions change, build all three targets with the proposed pins and run
`piper-worker --check` on each. Open or refresh a pull request only after all three
pass. On failure, report the failed check and leave the committed pins intact.
Merging the update does not publish a worker.

## Publish one release for all three targets

Version the worker in its own [Cargo.toml](../../src/speech/providers/piper/worker/Cargo.toml).
Pushing a `piper-vX.Y.Z` tag matching that version triggers `release-piper.yml`
in this repository. Manual runs build and verify without publishing.

Build `linux-x86_64`, `linux-aarch64` and `macos-aarch64` in parallel from the tagged commit. After
all self-checks pass, publish one GitHub Release containing three
`altumflow-piper-X.Y.Z-<platform>.zip` files, `SHA256SUMS`, a `manifest.json`
with version, filenames, sizes and hashes, and corresponding sources and build
instructions. Keep Altumflow's Latest release unchanged. Never replace published
archives under an existing tag.

## Adopt a worker in Altumflow

After publication, the release workflow checks out the default branch and
requires its worker version to match the release tag. It downloads the published
manifest and ZIPs, checks the manifest against the digest from the build, and
verifies all three archives against the manifest. It commits only
[`package.rs`](../../src/speech/providers/piper/package.rs), `package_linux_aarch64.rs` and
[`package_macos.rs`](../../src/speech/providers/piper/package_macos.rs) directly
to the default branch. These files are generated entirely from verified release
data. Upstream dependency changes still require a pull request.

Skip the commit when all three files already match. Never force-push. A rejected
push leaves the release intact and the adoption job can be retried separately.

Keep the [installer](../../src/speech/providers/piper/runtime.rs) pinned to the
URL, size and SHA-256 compiled into each Altumflow build. **Install Piper**
verifies the archive and runs the worker self-check before replacing the local
runtime. Shipping a new Altumflow build changes the recommended worker version
without replacing an existing installation.

## Check for worker updates only in Piper settings

Compare versions once when the user enters the Piper settings panel and only
if Piper is the active speech provider. Selecting Piper and thereby opening its
panel counts as entry. Skip the check when speech is disabled or another
provider is selected. App startup, app upgrades, opening other settings,
panel redraws, and reading text aloud never trigger an update check.

The check works offline. Compare the installed worker's semantic version with
the recommended version compiled into Altumflow. Track the communication
protocol version separately and include it in the release manifest. This check
never queries GitHub, polls in the background, or downloads a worker.

Choosing **Download** or **Re-download** for a voice also requests installation
if the worker is missing. Start the voice download only after installation
succeeds. Cancelling the installation cancels the pending voice download.
Voice downloads never replace an existing worker.

| Local worker | Piper settings | Playback |
| --- | --- | --- |
| Missing | Install | Unavailable |
| Damaged | Repair | Unavailable |
| Unsupported protocol | Update required | Unavailable |
| Compatible and older | Update available | Keep using the installed worker |
| Compatible and current or newer | Installed | Keep using the installed worker without downgrading |

Show the installed and recommended versions when an update is available.
Playback may reject an unsupported protocol and direct the user to Piper
settings, but it must not compare release versions or prompt for an optional
update.

## Replace the worker only on user request

Record the version, protocol version, platform, and archive SHA-256 in
`native/installed.json`. The record describes the installation and does not
prove file integrity. A different archive hash alone does not imply damage.
For legacy installations with only `native/ready`, identify known releases
by their recorded digest where possible.

When the user chooses Install, Update, or Repair, verify the pinned archive
and run `--check`, `--version`, and `--protocol-version` on the staged worker.
Confirm the reported versions match the pinned metadata before atomically
replacing the runtime and its installation record. Preserve the previous
installation on failure or cancellation, and keep downloaded voices and
dictionaries across updates.
