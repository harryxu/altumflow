# Adding a speech provider

You'll build **Simulated speech** in three examples. First, make the speaker button run a two-second timer. Then let the user change the duration in Settings. Finally, require a simulated voice model and help the user install it from the translation popup.

Each example builds on the previous one. You'll use Altumflow's own windows throughout. You can try every step without an audio device, a model file, or an API key.

## Which files do I need?

| File | What it does | Your task |
| --- | --- | --- |
| [`src/speech/settings.rs`](../src/speech/settings.rs) | Defines how Settings lists providers and asks each one for its controls and a session. | Read the `SpeechProviderSettings` trait. |
| [`src/speech.rs`](../src/speech.rs) | Defines a playback request, its result, and the session that owns the engine. | Read the `SpeechBackend` and `Playback` traits. |
| `src/settings/speech/simulated_speech.rs` | Holds the provider you'll write, including its settings panel and timer. | Create this file in Example 1. Implement all three traits here. |
| [`src/settings/speech.rs`](../src/settings/speech.rs) | Implements `SpeechSettings` for `SpeechPreferences`. It lists providers, saves the selection, and looks up the selected provider. | Register your provider here once. |
| [`src/popup/speech.rs`](../src/popup/speech.rs) | Handles **Read aloud**, **Stop**, and the **Speech settings** button on configuration errors. | Leave this file unchanged. The popup works with any registered provider. |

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

Create `src/settings/speech/simulated_speech.rs` and paste in this complete first version. Follow the call from `open_session` to `TimerBackend::speak`. The session keeps the backend for later clicks. Each click that starts playback gets its own `TimerPlayback` handle.

```rust
use std::time::Duration;

use altumflow::speech::{
    Playback, SpeechBackend, SpeechCompletion, SpeechError, SpeechProvider,
    SpeechProviderId, SpeechRequest, SpeechSession,
    settings::{SpeechProviderSettings, SpeechSettingsChanged},
};
use gpui_kit::{
    AnyView, App, BackgroundExecutor, Context, Task, Window, div, prelude::*,
};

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
```

### Step 2. Register the provider in debug builds

Open [`src/settings/speech.rs`](../src/settings/speech.rs). Just below `mod mock;`, add these two lines.

```rs
#[cfg(debug_assertions)]
mod simulated_speech;
```

In the same file, find `SpeechPreferences::load`. Add this entry inside the `providers` vector, just after `mock::local_api(config.clone(), saved),`.

```rs
#[cfg(debug_assertions)]
Rc::new(simulated_speech::SimulatedSpeech::default()),
```

Keep both attributes. One excludes the module from release builds and the other excludes the reference to it.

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

Keep working in `src/settings/speech/simulated_speech.rs`. You'll change the settings and the panel. Leave `TimerBackend`, `TimerPlayback`, and the registration alone.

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

For settings that survive a restart, see [`src/settings/speech/mock.rs`](../src/settings/speech/mock.rs). Follow `local_model` and `ModelPanel` to see how **Download model** saves a flag in `config.yml`. For a text field with a **Save URL** button, follow `local_api` and `ApiPanel::save`. Both built-in mocks run in debug builds and work offline.

## Replacing the timer with a speech engine

For a working example, follow **macOS Speech** from its [settings panel](../src/settings/speech/macos.rs) to the [Rust backend](../src/speech/macos.rs). The [Swift bridge](../src/speech/macos.swift) creates an `AVSpeechSynthesizer` on the first reading and uses its delegate to report when an utterance finishes.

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

Run `cargo test speech_session` to see the [popup lifecycle tests](../src/popup/tests/speech_session.rs). They use a test backend that records when it opens, plays, stops, and drops. Run `cargo test --doc` to compile the complete provider in Example 1.

For a real engine, count live models in the worker and try these actions with one popup.

| Action | Expected result |
| --- | --- |
| Open the popup and type a word. | No model has loaded. |
| Play the same word twice. | The worker loads the model once. |
| Click **Stop**. | Playback ends. The session can keep the model for replay. |
| Close the popup during playback. | Audio stops, the worker exits, and the count returns to zero. |
| Reopen the popup, play once, wait for playback to finish, then close it. | The idle model also leaves memory. Downloaded files stay on disk. |

If the count stays above zero, look for a reference in application settings, a global cache, or a detached task. Dropping the backend should signal the worker to exit without blocking the UI thread.

### Piper platform support

Altumflow registers Piper on both Linux and macOS. In [`src/speech.rs`](../src/speech.rs), `#[cfg(target_os = "macos")]` applies only to `pub mod macos;`. The [provider list](../src/settings/speech.rs) also includes Piper on both platforms.

The [Piper backend](../src/speech/piper.rs) uses `std::os::unix::net::UnixStream::pair()` to send text to the [Python worker](../src/speech/piper/worker.py) and receive playback updates. To port this backend to Windows, replace that Unix-specific connection with a Windows-compatible channel. Keep cancellation responsive while the worker loads a model or synthesizes audio.
