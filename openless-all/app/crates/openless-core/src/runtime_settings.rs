//! Applies Core-owned side effects after committed preference changes.
//!
//! Host runtimes keep one instance of this type and call it after a preference
//! event. Platform adapters remain responsible for their native effects. Core
//! owns the effects that must be identical on every host.

use crate::{net, ChannelKind, OpenLessBackend, UserPreferences};

#[derive(Default)]
pub struct LiveSettings {
    thinking: Option<bool>,
}

impl LiveSettings {
    pub async fn apply(&mut self, core: &OpenLessBackend, prefs: &UserPreferences) {
        if net::use_system_proxy() != prefs.use_system_proxy {
            net::set_use_system_proxy(prefs.use_system_proxy);
        }
        if self
            .thinking
            .is_some_and(|last| last != prefs.llm_thinking_enabled)
        {
            if let Err(error) = core.invalidate_channel_tests(ChannelKind::Llm).await {
                log::warn!("Failed to invalidate model checks: {:?}", error.code);
                return;
            }
        }
        self.thinking = Some(prefs.llm_thinking_enabled);
    }
}
