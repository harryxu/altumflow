# Adding a translation provider

A translation provider owns one result section in the popup and one page in Settings. The example below adds **Pocket dictionary**, an offline English-to-Chinese dictionary with two entries. It starts disabled so you can test the switch and check that the app remembers your choice.

## Where the code lives

Each provider has a directory under [`src/translation/providers/`](../src/translation/providers/). Google Translate has two backends because users can choose between free and cloud translation. Both modes share one provider ID.

| File | Responsibility |
| --- | --- |
| [`google/mod.rs`](../src/translation/providers/google/mod.rs) | Defines the provider's identity, sends requests, and parses responses. |
| [`google/settings.rs`](../src/translation/providers/google/settings.rs) | Loads credentials, renders the settings panel, and selects the backend for the current mode. |
| [`google/icon.svg`](../src/translation/providers/google/icon.svg) | Supplies the icon that `icon()` embeds with `include_bytes!("icon.svg")`. |
| [`google/tests.rs`](../src/translation/providers/google/tests.rs) | Checks requests and responses against a local HTTP server. |
| [`providers/mod.rs`](../src/translation/providers/mod.rs) | Registers each provider once, in default display order. |

The [translation workflow](../src/translation/workflow.rs) tracks requests by provider ID. When the user submits text, the popup asks [`AppSettings`](../src/settings.rs) for each expanded provider's backend. It runs `translate` on a background worker. The workflow ignores stale results if the user submits new text before a request finishes.

## Implement the dictionary

Create `src/translation/providers/pocket/mod.rs`. The [translation traits](../src/translation.rs) separate the provider's identity from its translation work. This dictionary has no connection or credentials to store, so one type can implement both traits.

```rust
mod settings;

pub(super) use settings::provider_settings;

use crate::translation::{
    Language, ProviderId, Translation, TranslationBackend, TranslationError, TranslationProvider,
};

struct Pocket;

impl TranslationProvider for Pocket {
    fn id(&self) -> ProviderId {
        ProviderId("pocket")
    }

    fn name(&self) -> &'static str {
        "Pocket dictionary"
    }
}

impl TranslationBackend for Pocket {
    fn translate(
        &self,
        source: &str,
        source_language: Option<Language>,
        target: Language,
    ) -> Result<Translation, TranslationError> {
        if target != Language::Chinese
            || source_language.is_some_and(|lang| lang != Language::English)
        {
            return Err(TranslationError::Runtime("Choose English to Chinese."));
        }

        let text = match source.trim().to_ascii_lowercase().as_str() {
            "hello" => "你好",
            "thank you" => "谢谢",
            _ => return Err(TranslationError::Runtime("No entry in Pocket dictionary.")),
        };
        Ok(Translation { text: text.to_owned() })
    }
}

#[test]
fn pocket_lookup() {
    let result = Pocket.translate(" Hello ", None, Language::Chinese).unwrap();
    assert_eq!(result.text, "你好");
    assert!(Pocket.translate("hello", Some(Language::French), Language::Chinese).is_err());
    assert!(Pocket.translate("unknown", None, Language::Chinese).is_err());
}
```

With **Auto detect**, the popup passes `None` for the source language. Pocket accepts that choice and looks up the text as English. An explicit source language takes precedence.

Keep `pocket` stable. The app uses it in `translators.pocket.enabled`, `translators.pocket.expanded`, and `translator_order`. You can change the display name without losing those preferences.

## Connect the settings panel

Create `src/translation/providers/pocket/settings.rs`. The settings sidebar already draws the enable switch. [`ProviderToggle`](../src/settings/preferences.rs) reads and saves its value. The panel below tells users which phrases they can try.

```rust
use std::{rc::Rc, sync::Arc};

use gpui::{AnyElement, App, Context, Entity, EventEmitter, Window, div, prelude::*};

use super::Pocket;
use crate::settings::{
    AppSettings, ProviderChanged, ProviderPanel, ProviderSettings, SettingsWindow, matches_query,
    preferences::{ConfigFile, ProviderToggle},
};
use crate::translation::{TranslationBackend, TranslationProvider};

pub(crate) fn provider_settings(
    config: ConfigFile,
    cx: &mut Context<AppSettings>,
) -> Rc<dyn ProviderSettings> {
    Rc::new(Settings(cx.new(|_| State(ProviderToggle::load(&Pocket, config)))))
}

struct State(ProviderToggle);
impl EventEmitter<ProviderChanged> for State {}

struct Settings(Entity<State>);

impl ProviderSettings for Settings {
    fn provider(&self) -> &dyn TranslationProvider {
        &Pocket
    }

    fn is_enabled(&self, cx: &App) -> bool {
        self.0.read(cx).0.is_enabled()
    }

    fn set_enabled(&self, enabled: bool, cx: &mut App) {
        self.0.update(cx, |state, cx| {
            state.0.set_enabled(enabled);
            cx.emit(ProviderChanged(Pocket.id()));
            cx.notify();
        });
    }

    fn backend(&self, cx: &App) -> Option<Arc<dyn TranslationBackend>> {
        if self.is_enabled(cx) { Some(Arc::new(Pocket)) } else { None }
    }

    fn subscribe_changes(&self, cx: &mut Context<AppSettings>) {
        cx.subscribe(&self.0, |_, _, event: &ProviderChanged, cx| cx.emit(*event))
            .detach();
    }

    fn open_panel(
        &self,
        _: &mut Window,
        cx: &mut Context<SettingsWindow>,
    ) -> Box<dyn ProviderPanel> {
        cx.observe(&self.0, |_, _, cx| cx.notify()).detach();
        Box::new(Panel(self.0.clone()))
    }
}

struct Panel(Entity<State>);

impl ProviderPanel for Panel {
    fn has_match(&self, query: &str, _: &App) -> bool {
        matches_query(query, &["Pocket dictionary", "English", "Chinese", "offline"])
    }

    fn render(&self, _: &str, cx: &App) -> AnyElement {
        div()
            .child("English to Chinese. Try hello or thank you.")
            .when(self.0.read(cx).0.save_failed(), |panel| {
                panel.child("Could not save this setting.")
            })
            .into_any_element()
    }
}
```

The panel and the switch share one GPUI entity. When the switch changes, `cx.notify()` lets the window redraw. The subscription forwards `ProviderChanged` to the popup so it can refresh the affected result. Emit the same event after applying a new API key or installing a dictionary.

## Register and test Pocket

In [`src/translation/providers/mod.rs`](../src/translation/providers/mod.rs), add `mod pocket;` beside the other module declarations. Append this entry to the vector in `builtins` after the macOS entries. Leave it outside their platform guards.

```rs
pocket::provider_settings(config.clone(), cx),
```

Add `ProviderId("pocket")` at the end of each expected provider list in the [settings order tests](../src/settings/tests.rs). The app appends new providers after those in the user's saved order.

```sh
cargo test pocket_lookup
cargo test
cargo run -- translate
```

Quit any running instance before starting the new build. Open Settings, search for `offline`, and enable **Pocket dictionary**. Disable other providers if you want the entire check to stay offline. In the popup, expand Pocket, choose English and Chinese, type `hello`, and press Enter. Expect `你好`. Try `thank you` and then an unknown word. Restart the app and check that Pocket is still enabled.

## Handle missing credentials or data

| State | What the provider returns |
| --- | --- |
| Disabled | `backend()` returns `None`. |
| Enabled, missing setup | Return `Some(Arc::new(UnconfiguredBackend("Download the dictionary in Settings.")))` from `backend()`, or return `TranslationError::Configuration` from `translate` if the worker discovers the problem. The popup offers a link to the provider's settings. |
| Enabled, request failed | Return `TranslationError::Runtime` for a missing entry, timeout, or unsupported language pair. The user can change the request and try again. |

Import `UnconfiguredBackend` from `crate::translation`. For downloaded data, see [ECDICT's database checks](../src/translation/providers/ecdict/mod.rs) and [download controls](../src/translation/providers/ecdict/settings.rs). For credentials, follow [Google's keyring code](../src/translation/providers/google/settings.rs). Keep keys out of `config.yml` and omit keys and translation text from diagnostics.
