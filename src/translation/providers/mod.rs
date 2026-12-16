mod bing;
mod ecdict;
mod freedict;
mod google;
#[cfg(target_os = "macos")]
mod macos_dictionary;
#[cfg(target_os = "macos")]
mod macos_translation;

use std::rc::Rc;

use gpui::Context;

use crate::settings::{AppSettings, ProviderSettings, preferences::ConfigFile};

/// Built-in providers in default display order, before applying the saved order.
pub(crate) fn builtins(
    config: &ConfigFile,
    cx: &mut Context<AppSettings>,
) -> Vec<Rc<dyn ProviderSettings>> {
    vec![
        google::provider_settings(config.clone(), cx),
        bing::provider_settings(config.clone(), cx),
        ecdict::provider_settings(config.clone(), cx),
        freedict::provider_settings(config.clone(), cx),
        #[cfg(target_os = "macos")]
        macos_dictionary::provider_settings(config.clone(), cx),
        #[cfg(target_os = "macos")]
        macos_translation::provider_settings(config.clone(), cx),
    ]
}
