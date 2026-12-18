# Adding a speech provider

**Simulated speech** runs a silent timer when you click **Read aloud**. Start with two seconds, add a duration switch, then make the provider ask for a simulated voice model. You can try each step offline without an audio device or an API key.

## Where the code lives

Each speech provider has a directory under [`src/speech/providers/`](../src/speech/providers/). For example, [Edge TTS](../src/speech/providers/edge/) keeps playback in `mod.rs`, controls and saved preferences in `settings.rs`, and its client, audio output, and voice catalog in separate files.

| File | Responsibility |
| --- | --- |
| [`src/speech.rs`](../src/speech.rs) | Defines requests, playback handles, and the session the popup owns. |
| [`src/speech/settings.rs`](../src/speech/settings.rs) | Defines how a provider supplies a panel and opens a session. |
| [`src/speech/providers/mod.rs`](../src/speech/providers/mod.rs) | Registers the built-in providers in menu order and sets the platform default. |
| [`src/settings/speech.rs`](../src/settings/speech.rs) | Saves the selection, displays the selected panel, and forwards configuration changes to the popup. |
| [`src/popup/speech.rs`](../src/popup/speech.rs) | Starts and stops playback and opens Speech settings when setup is incomplete. |

Altumflow saves the selected ID in `speech.provider` in `config.yml`. A missing key selects macOS Speech on macOS and leaves speech off on Linux. An explicit `null` or an unknown ID leaves speech off on both platforms. Store each provider's own preferences under `speech.<id>` using [`ConfigFile`](../src/config.rs).

## Which interfaces do I implement?

Altumflow already implements `SpeechSettings` and `SpeechSession`. Your provider implements three traits. In this tutorial, `SimulatedSpeech` implements `SpeechProviderSettings`, `TimerBackend` implements `SpeechBackend`, and `TimerPlayback` implements `Playback`.

| Trait method | When it runs | What your code supplies |
| --- | --- | --- |
| `SpeechProviderSettings::provider` | Settings needs the identity of a provider. | A display name and a stable ID. Altumflow saves the ID under `speech.provider` in `config.yml`. |
| `SpeechProviderSettings::open_panel` | Settings shows the selected provider's controls. | A GPUI view. For now, it shows one line of text. |
| `SpeechProviderSettings::open_session` | The user clicks **Read aloud** and the popup has no session yet. | A new `SpeechSession` containing your backend, or a reason setup is incomplete. |
| `SpeechBackend::speak` | The popup starts a reading. | A handle it can stop immediately. The background task calls `complete(Ok(()))` when playback finishes. |
| `Playback::stop` | The user interrupts a reading. | Cancellation of that request. Dropping the GPUI task cancels the timer. |

## Example 1. Play for two seconds

### Step 1. Create the provider

Create `src/speech/providers/simulated_speech/mod.rs`. Start with an inline `settings` module so you can compile the whole example at once. If you read this on GitHub, skip the line starting with `# ` that imports the library for the documentation test.

Each reading gets a separate timer and playback handle. The popup keeps the backend for later readings.

```rust,standalone_crate
# pub use altumflow::speech; fn main() {}
pub use settings::SimulatedSpeech;

use std::time::Duration;

use crate::speech::{Playback, SpeechBackend, SpeechCompletion, SpeechRequest};
use gpui_kit::{BackgroundExecutor, Task};

struct TimerBackend {
    executor: BackgroundExecutor,
    duration: Duration,
}

impl SpeechBackend for TimerBackend {
    fn speak(&mut self, _: SpeechRequest, complete: SpeechCompletion) -> Box<dyn Playback> {
        let timer = self.executor.timer(self.duration);
        let task = self.executor.spawn(async move {
            timer.await;
            complete(Ok(()));
        });
        Box::new(TimerPlayback(task))
    }
}

struct TimerPlayback(Task<()>);

impl Playback for TimerPlayback {
    fn stop(self: Box<Self>) {
        drop(self.0);
    }
}

mod settings {
    use std::time::Duration;

    use super::TimerBackend;
    use crate::speech::{
        SpeechError, SpeechProvider, SpeechProviderId, SpeechSession,
        settings::{SpeechProviderSettings, SpeechSettingsChanged},
    };
    use gpui_kit::{AnyView, App, Context, Window, div, prelude::*};

    #[derive(Default)]
    pub struct SimulatedSpeech;

    impl SpeechProviderSettings for SimulatedSpeech {
        fn provider(&self) -> SpeechProvider {
            SpeechProvider {
                id: SpeechProviderId("simulated-speech"),
                name: "Simulated speech",
            }
        }

        fn open_panel(&self, _: SpeechSettingsChanged, _: &mut Window, cx: &mut App) -> AnyView {
            cx.new(|_| Panel).into()
        }

        fn open_session(&self, cx: &App) -> Result<SpeechSession, SpeechError> {
            Ok(SpeechSession::new(TimerBackend {
                executor: cx.background_executor().clone(),
                duration: Duration::from_secs(2),
            }))
        }
    }

    struct Panel;

    impl Render for Panel {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().child("Playback is silent and lasts two seconds.")
        }
    }
}
```

Move the contents of `mod settings { ... }` into `simulated_speech/settings.rs`, including its imports. Replace the entire inline module in `mod.rs` with `mod settings;`. Keep the `pub use` line so the registry can construct `SimulatedSpeech`.

### Step 2. Register the provider in debug builds

Add the module declaration alongside the other providers in [`src/speech/providers/mod.rs`](../src/speech/providers/mod.rs).

```rs
#[cfg(debug_assertions)]
mod simulated_speech;
```

Append this entry to the vector in `builtins`. Keep the same guard on both the declaration and the entry so release builds omit the example.

```rs
#[cfg(debug_assertions)]
Rc::new(simulated_speech::SimulatedSpeech::default()),
```

### Step 3. Try playback and cancellation

If Altumflow is already running, quit it first. Otherwise the command can open a popup in the old process. From the repository root, run the debug build.

```sh
cargo run -- translate
```

For each later example, quit the resident app and run the same command again. Closing the popup alone leaves the app running.

1. Click the gear, open **Speech**, and select **Simulated speech**. You should see the sentence from `Panel::render`.
2. Return to the popup. Type `hello` in the source field and click **Read aloud** without pressing Enter. The speaker changes to **Stop** for two seconds, then returns. You won't hear audio.
3. Click **Read aloud** again and edit the text before the timer finishes. The speaker should return immediately. Try the same thing with **Stop**.

Opening the popup alone creates no backend. When the timer completes, the popup calls `SpeechSession::finish` to release the handle. If you interrupt it, `SpeechSession::stop` calls your handle's `stop` method. The next reading in the same popup can reuse the backend.

## Example 2. Let the user choose five seconds

Make the remaining changes in `src/speech/providers/simulated_speech/settings.rs`. The timer already accepts a duration.

### Step 1. Give the provider a setting

Replace `#[derive(Default)]` and `pub struct SimulatedSpeech;` with the following imports and definition.

```rs
use std::{cell::Cell, rc::Rc};
use gpui_kit::component::switch::Switch;

#[derive(Clone, Default)]
pub struct SimulatedSpeech {
    long: Rc<Cell<bool>>,
}
```

Settings can drop the panel when the user switches providers. Keeping the value on `SimulatedSpeech` lets it survive that switch. Cloning the provider shares the same cell with the panel. The value starts at `false` each time the app launches.

### Step 2. Pass the setting to the panel and the backend

Inside `impl SpeechProviderSettings for SimulatedSpeech`, keep `provider` and replace the other two methods.

```rs
fn open_panel(&self, changed: SpeechSettingsChanged, _: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|_| Panel {
        settings: self.clone(),
        changed,
    })
    .into()
}

fn open_session(&self, cx: &App) -> Result<SpeechSession, SpeechError> {
    let seconds = if self.long.get() { 5 } else { 2 };
    Ok(SpeechSession::new(TimerBackend {
        executor: cx.background_executor().clone(),
        duration: Duration::from_secs(seconds),
    }))
}
```

The backend takes a snapshot of the duration when the session opens. If the user changes the switch, the popup needs to discard that session.

### Step 3. Add the switch and notify the popup

Replace `struct Panel;` and the entire `impl Render for Panel` block with this code.

```rs
struct Panel {
    settings: SimulatedSpeech,
    changed: SpeechSettingsChanged,
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let duration = Switch::new("simulated-speech-long")
            .label("Play for five seconds")
            .checked(self.settings.long.get())
            .on_change(cx.listener(|panel, checked: &bool, _, cx| {
                panel.settings.long.set(*checked);
                (panel.changed)(cx);
                cx.notify();
            }));

        div().flex().flex_col().child(duration)
    }
}
```

The two notifications have different jobs. `(panel.changed)(cx)` tells the popup to stop playback and drop its session. `cx.notify()` asks GPUI to redraw the panel. If you add a **Save** button later, call `changed` only after you validate and apply a new value.

### Step 4. Check the new duration

Restart the debug build. Play `hello` once with the switch off. Turn on **Play for five seconds** and play it again. The **Stop** icon should now stay visible for five seconds. Switch to another provider and back. The switch should still be on.

## Example 3. Help the user install a missing model

You'll simulate a local model with one more boolean. The provider should appear in Settings even before the model is available. The popup will check readiness when the user asks to play something.

### Step 1. Track whether the model is installed

In the same file, add a field below `long` in `SimulatedSpeech`.

```rs
installed: Rc<Cell<bool>>,
```

The derived default gives you a missing model on every fresh launch. At the beginning of `open_session`, before `let seconds = ...`, insert this check.

```rs
if !self.installed.get() {
    return Err(SpeechError::Configuration(
        "Install the simulated voice model in Speech settings.",
    ));
}
```

A configuration error gives the user a way to fix the problem. The popup supplies the warning and the button that opens Settings. No backend exists yet.

### Step 2. Add an installation control

In `Panel::render`, keep the `let duration = ...` statement. Replace only the final line, `div().flex().flex_col().child(duration)`, with this block.

```rs
let installed = Switch::new("simulated-speech-installed")
    .label("Simulate an installed voice model")
    .checked(self.settings.installed.get())
    .on_change(cx.listener(|panel, checked: &bool, _, cx| {
        panel.settings.installed.set(*checked);
        (panel.changed)(cx);
        cx.notify();
    }));

div().flex().flex_col().child(installed).child(duration)
```

### Step 3. Walk through setup from the popup

1. Restart the debug build. Select **Simulated speech** if needed and leave the model switch off.
2. Type `hello` and click **Read aloud**. Look for **Speech is not configured** and the message you wrote in Step 1.
3. Click **Speech settings**. Turn on **Simulate an installed voice model**. Return to the popup and click **Read aloud** again. The timer should run.
4. Turn the model switch off and try again. The warning should return. If playback still works, check that the model switch calls `(panel.changed)(cx)` after updating the cell.

For settings that survive a restart, see how [Mock local model](../src/speech/providers/mock_model/settings.rs) saves the download flag and [Mock local API](../src/speech/providers/mock_api/settings.rs) validates and saves an endpoint in `ApiPanel::save`. Both debug providers use the same [silent backend](../src/speech/providers/mock.rs).

## Replacing the timer with a speech engine

For a working example, follow **macOS Speech** from its [settings panel](../src/speech/providers/macos/settings.rs) to the [Rust backend](../src/speech/providers/macos/mod.rs). The [Swift bridge](../src/speech/providers/macos/macos.swift) creates an `AVSpeechSynthesizer` on the first reading and uses its delegate to report when an utterance finishes.

Keep the settings and popup behavior you just tested. Replace the timer in `TimerBackend::speak` with work for your engine. Change `_: SpeechRequest` to `request: SpeechRequest` so you can read the fields below.

| Field | How to use it |
| --- | --- |
| `text` | Read the source text captured at click time, including unsubmitted edits. |
| `language` | Use the explicit source language or a detection for this exact text. For `None`, detect locally and use English if ambiguous. |
| `voice` | Use the requested voice or the provider default. |
| `rate` | Use the requested speed multiplier or the provider default. A value of `1.0` means normal speed. |

`open_session` runs on the UI thread. Check prerequisites already in memory there. Return a playback handle promptly from `speak` and load the model on a background worker. The backend should own the worker and the loaded model. Check that the model supports each new request's language before reusing it.

Call `complete` once when audio finishes or playback fails. If you report success as soon as synthesis ends, the popup can drop the playback handle while the user is still listening. Use `SpeechError::Configuration` for a missing voice and `SpeechError::Runtime` for a failure such as an unavailable audio device. The popup drops a failed session and waits for the next click. Never forward the text to another provider automatically.

Make both `Playback::stop` and dropping the handle cancel the request, even during model loading. Editing the source text, changing the source language, or replacing the selection can all interrupt playback. Each request has its own result channel, so a late callback from a cancelled request cannot finish the next reading.

### Check when the model leaves memory

Run `cargo test speech_session` to see the [popup lifecycle tests](../src/popup/tests/speech_session.rs). They use a test backend that records when it opens, plays, stops, and drops. Run `cargo test --doc` to compile the backend and panel in Example 1.

For a real engine, count live models in the worker and try these actions with one popup.

| Action | Expected result |
| --- | --- |
| Open the popup and type a word. | No model has loaded. |
| Play the same word twice. | The worker loads the model once. |
| Click **Stop**. | Playback ends. The session can keep the model for replay. |
| Close the popup during playback. | Audio stops, the worker exits, and the count returns to zero. |
| Reopen the popup, play once, wait for playback to finish, then close it. | The idle model also leaves memory. Downloaded files stay on disk. |

If the count stays above zero, look for a reference in application settings, a global cache, or a detached task. Dropping the backend should signal the worker to exit without blocking the UI thread.

### Edge TTS voice list

The [Edge TTS client](../src/speech/providers/edge/client.rs) uses `msedge-tts` for both voice discovery and speech synthesis. We deferred switching voice discovery to `curl` because Altumflow would need to track changes to the endpoint and request headers and verify system proxy support.

On macOS arm64 at commit `65c839a`, a prototype replaced only the `reqwest`-backed voice list request with `curl` and kept WebSocket synthesis intact. The release executable shrank from 28.82 MiB to 27.30 MiB. This 1.52 MiB saving predates the release profile and linker changes. If revisiting the switch, measure it against the current build and test voice refresh with and without a proxy, including timeout and cached voice fallback.

### Piper platform support

The [registry](../src/speech/providers/mod.rs) includes Piper on Linux and macOS in both debug and release builds. The macOS guard applies to the native speech provider.

The [Piper backend](../src/speech/providers/piper/mod.rs) uses a Unix socket pair to send one JSON line per reading and receive progress and completion bytes. Linux x86_64, Linux aarch64 and macOS aarch64 start the [Rust worker](../src/speech/providers/piper/worker/src/main.rs). Other supported targets use the [Python worker](../src/speech/providers/piper/worker.py). The popup session reuses the process for the same voice. Cancellation terminates the child even during model loading or inference. A Windows port needs an interruptible transport available on Windows.

#### Native Piper runtimes

Run `scripts/package-piper-linux.sh` on Linux x86_64 or Linux aarch64 with Rust, ALSA development files, GCC/G++, GNU Binutils, CMake 3.26+, Ninja, curl, tar and zip. The script selects the host architecture automatically. Build on the oldest supported distribution to set the glibc and libstdc++ baseline.

Run `scripts/package-piper-macos.sh` on Apple Silicon with the Xcode Command Line Tools, native arm64 Rust, CMake 3.26+, Ninja, curl, tar and zip. The script checks the architecture and code signature of the worker and both dynamic libraries. ONNX Runtime 1.32.0 requires macOS 14 or later.

Both scripts require Python 3.11+ and use [pinned dependencies](../scripts/piper-dependencies.toml). They verify cached or downloaded archives under `target/piper-inputs/` before extraction. If an archive changes under the same revision, investigate the mismatch before changing the pin. For eSpeak NG 1.52, the script exposes the existing clause terminator function through the API Piper expects.

Each build checks the worker, its version and its protocol before writing `target/altumflow-piper-<version>-<platform>.zip`. Platform identifiers are `linux-x86_64`, `linux-aarch64` and `macos-aarch64`. The ZIP includes `versions.txt` with upstream revisions and hashes. Local packaging leaves the application download URLs unchanged.

#### Release a native worker

See [ADR 0010](adr/0010-piper-worker-releases.md). Allow GitHub Actions to create pull requests for dependency updates. The release workflow uses the built-in `GITHUB_TOKEN` with `contents: write` and requires permission to push directly to the default branch.

1. The daily dependency workflow runs at 00:17 UTC. It tests proposed pins on all three targets before opening a PR. Run `python3 scripts/piper-dependencies.py update` to refresh them locally. Review changes before merging. This does not release a worker.
2. Set the version in [the worker manifest](../src/speech/providers/piper/worker/Cargo.toml) and update its Cargo.lock. Change [protocol-version](../src/speech/providers/piper/protocol-version) only for an incompatible protocol change. Commit on the default branch. Manually dispatch **Release Piper worker** to check all three packages without publishing.
3. Push a matching tag, for example `piper-v0.1.0`. The release includes all three ZIPs, `manifest.json`, `SHA256SUMS`, and sources with these instructions. The sources archive contains the tagged tree, upstream source tarballs and vendored worker crates. Packaging fetches the prebuilt ONNX Runtime asset identified by the lock file. To build using the bundled crates, configure Cargo's crates.io source replacement to point to the extracted `vendor/` directory.
4. The `adopt` job verifies the default branch's worker version, downloads the published manifest and ZIPs, and verifies their hashes against the build. It commits only the [Linux x86_64](../src/speech/providers/piper/package.rs), [Linux aarch64](../src/speech/providers/piper/package_linux_aarch64.rs) and [macOS](../src/speech/providers/piper/package_macos.rs) download metadata directly to the default branch. Check the workflow summary for the commit link or confirmation that all three files already match.
5. If the branch advances or rejects the push, the release remains published. Resolve the cause and rerun only the failed `adopt` job if the worker version still matches. Never move the tag or replace the published assets.

#### Client installation

The platform in `native/installed.json` must match exactly. If an older installation uses an `arm64` suffix, choose **Repair** in Piper settings to reinstall the worker.

**Install Piper** checks for the ZIP under `$XDG_DATA_HOME/altumflow/piper` (default `~/.local/share/altumflow/piper`) first. Debug builds also look in the checkout’s `target/` directory. If the local ZIP is missing or fails the size or SHA-256 check, the installer fetches the pinned release asset without modifying the local ZIP. All paths use the same verification, staged extraction and worker self-check before the atomic switch to `native/`. The previous Python setup lives in `runtime/`. Voice files remain at the top level. Japanese installs only the dictionary files and license from the pinned pyopenjtalk-plus wheel into `openjtalk/` beside the model.
