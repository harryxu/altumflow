# Adding a speech provider

The translation popup creates a `SpeechSession` the first time the user clicks **Read aloud** with a configured provider. Replaying a word reuses the same engine. Closing the popup ends the session. The next time the popup opens, the engine stays unloaded until the user requests playback.

To try this in a debug build, run `cargo run -- translate`. Open **Settings > Speech**, choose **Mock local model**, and click **Download model**. Type a word in the source field and click the speaker button without pressing Enter. The button changes to **Stop** while a timer simulates playback. The mock downloads no files and produces no audio.

## Who owns the model?

The [settings page](../src/settings/speech.rs) calls `SpeechSettings::providers` to list providers and `select` to save the user's choice. Users can select a provider before downloading its model. On the first playback request, the popup calls `selected` to look up the provider, then `open_session` to check its configuration and create the session.

To add a provider, implement [`SpeechProviderSettings`](../src/speech/settings.rs) and the [`SpeechBackend` and `Playback` traits](../src/speech.rs). Altumflow already implements `SpeechSettings` and `SpeechSession`.

| Object | What it owns | When Altumflow releases it |
| --- | --- | --- |
| `SpeechProviderSettings` | Saved options, model path, or service URL | The app exits |
| GPUI view returned by `open_panel` | Input fields, unsaved edits, and download progress | The user switches providers or closes Settings |
| `SpeechSession` | One `SpeechBackend` and the current playback handle | The popup closes, the active speech configuration changes, or playback fails |
| `SpeechBackend` | The engine, loaded model, and worker handles | The session ends |
| `Playback` | The task and cancellation logic for one request | Playback finishes or the user cancels it |

The [translation popup](../src/popup/speech.rs) calls `SpeechSession::speak` and waits asynchronously for the result. When playback ends, the popup calls `finish` to release the playback handle. If the user clicks **Stop**, edits the source text, changes the source language, or replaces the text with a new selection, the popup stops waiting and calls `stop`.

In either case, the backend can reuse the loaded model. If the model supports only one language, check the language of each new request before reusing it.

Keep downloaded model files on disk. The backend or a worker it manages should own the model in memory. A global cache, a settings object, or a detached background task can keep the model alive after the popup closes.

## Implement a provider with its own settings

In this example, you'll create a provider called `SimulatedSpeech`. It uses a timer to simulate two or five seconds of playback without producing audio. The duration setting stays in memory until the app exits. For examples that save settings to `config.yml`, see [Mock local model and Mock local API](../src/settings/speech/mock.rs).

Create `src/settings/speech/simulated_speech.rs` and add the following code.

```rust
use std::{cell::Cell, rc::Rc, time::Duration};

use altumflow::speech::{
    Playback, SpeechBackend, SpeechCompletion, SpeechError, SpeechProvider,
    SpeechProviderId, SpeechRequest, SpeechSession,
    settings::{SpeechProviderSettings, SpeechSettingsChanged},
};
use gpui_kit::{
    AnyView, App, BackgroundExecutor, Context, Task, Window,
    component::switch::Switch, prelude::*,
};

#[derive(Default)]
pub struct SimulatedSpeech {
    long: Rc<Cell<bool>>,
}

impl SpeechProviderSettings for SimulatedSpeech {
    fn provider(&self) -> SpeechProvider {
        SpeechProvider {
            id: SpeechProviderId("simulated-speech"),
            name: "Simulated speech",
        }
    }

    fn open_panel(
        &self,
        changed: SpeechSettingsChanged,
        _: &mut Window,
        cx: &mut App,
    ) -> AnyView {
        cx.new(|_| Panel { long: self.long.clone(), changed }).into()
    }

    fn open_session(&self, cx: &App) -> Result<SpeechSession, SpeechError> {
        let seconds = if self.long.get() { 5 } else { 2 };
        Ok(SpeechSession::new(Backend {
            executor: cx.background_executor().clone(),
            duration: Duration::from_secs(seconds),
        }))
    }
}

struct Panel {
    long: Rc<Cell<bool>>,
    changed: SpeechSettingsChanged,
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        Switch::new("simulated-speech-long")
            .label("Play for five seconds")
            .checked(self.long.get())
            .on_change(cx.listener(|panel, checked: &bool, _, cx| {
                panel.long.set(*checked);
                (panel.changed)(cx);
                cx.notify();
            }))
    }
}

struct Backend {
    executor: BackgroundExecutor,
    duration: Duration,
}

impl SpeechBackend for Backend {
    fn speak(&mut self, _: SpeechRequest, complete: SpeechCompletion) -> Box<dyn Playback> {
        let timer = self.executor.timer(self.duration);
        Box::new(Playing(self.executor.spawn(async move {
            timer.await;
            complete(Ok(()));
        })))
    }
}

struct Playing(Task<()>);

impl Playback for Playing {
    fn stop(self: Box<Self>) {
        drop(self.0);
    }
}
```

In [src/settings/speech.rs](../src/settings/speech.rs), declare `mod simulated_speech;`. Add `Rc::new(simulated_speech::SimulatedSpeech::default()),` to the `providers` list in `SpeechPreferences::load`. To keep this example out of release builds, put `#[cfg(debug_assertions)]` immediately before both the module declaration and the list entry. The two built-in mocks follow this pattern.

Altumflow stores the value of `SpeechProviderId("simulated-speech")` under `speech.provider`. Give each provider a unique, stable ID. If you rename the provider, keep its ID so Altumflow can restore the user's choice on the next launch.

When the switch changes, the panel invokes the `SpeechSettingsChanged` callback with `(panel.changed)(cx)`. The popup stops playback and drops the session. The next request uses the new duration. If your panel has a Save button, invoke the callback only after validating and applying a change. This lets playback continue while the user types a new URL.

## Connect a speech engine

`open_session` runs on the UI thread. Check the configuration already in memory. For example, if the user still needs to download a model, return `Err(SpeechError::Configuration("Download a voice model in Speech settings."))`. The popup displays the message and a button that opens Speech settings.

In `SpeechBackend::speak`, pass the request to a background worker and return a `Playback` handle immediately. The worker can load the model on the first request and reuse it for later requests. It must be able to receive a cancellation signal while the model loads. When the session ends, stop audio output and signal the worker to release the model and exit. Keep the UI thread free during loading and shutdown.

`SpeechRequest.text` contains the source text at the time of the click, including unsubmitted edits. The user's explicit source language takes priority in `language`. A detected language is valid only for the exact text that produced it. If the backend receives `None`, detect the language locally and use English for ambiguous short inputs. Use the provider defaults when `voice` or `rate` is unset. A rate of `1.0` means normal speed.

The worker can invoke `SpeechCompletion` once. Wait until the audio finishes playing before calling `complete(Ok(()))`. Reporting success as soon as synthesis finishes can cause the popup to release the playback handle halfway through a sentence.

If a voice is missing, use `SpeechError::Configuration` to explain how to install or select one. Use `SpeechError::Runtime` for failures such as an unavailable audio device. After a failure, wait for the user to click again. Never send the source text to another provider automatically.

In the example, dropping the handle cancels the GPUI task. If your engine plays audio on a separate thread or in a child process, make sure both `Playback::stop` and the handle's destructor can cancel that request. Each request has its own result channel, so a late callback from a cancelled request cannot end a later one.

## Verify resource cleanup

Run `cargo test speech_session` to check the [session lifecycle](../src/popup/tests/speech_session.rs). The test backend records when the engine opens, plays, stops, and drops. Closing the window must release the engine even when a test still holds a reference to the popup. Run `cargo test` to compile the example above as well.

For a real engine, add a temporary counter for loaded models. It should read zero when the popup opens. Replaying the same word should load the model only once. Close the popup during playback and verify that audio stops, the worker exits, and the counter returns to zero. Repeat the check after playback finishes to cover an idle session.
