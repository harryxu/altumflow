use std::rc::Rc;

use serde_json::Value;

use crate::{ConfigFile, speech::settings::SpeechProviderSettings};

pub mod edge;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(debug_assertions)]
mod mock;
#[cfg(debug_assertions)]
mod mock_api;
#[cfg(debug_assertions)]
mod mock_model;
pub mod piper;

#[cfg(target_os = "macos")]
pub const DEFAULT_PROVIDER: Option<&str> = Some(macos::ID);
#[cfg(not(target_os = "macos"))]
pub const DEFAULT_PROVIDER: Option<&str> = None;

/// Providers in the order shown in Speech settings.
pub fn builtins(config: &ConfigFile, saved: &Value) -> Vec<Rc<dyn SpeechProviderSettings>> {
    vec![
        #[cfg(target_os = "macos")]
        macos::provider(config.clone(), saved),
        Rc::new(piper::PiperSettings::default()),
        edge::provider(config.clone(), saved),
        #[cfg(debug_assertions)]
        mock_model::provider(config.clone(), saved),
        #[cfg(debug_assertions)]
        mock_api::provider(config.clone(), saved),
    ]
}
