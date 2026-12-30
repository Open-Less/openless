//! Channel identity is the credential scope. The provider type selects a protocol.

mod catalog;
mod failure;
pub use failure::ProviderFailure;
mod volcengine;

pub use catalog::*;
pub use volcengine::{VolcengineAuthMode, VolcengineService};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RealtimeAuthMode {
    #[default]
    Bearer,
    ApiKey,
    Headers,
}

impl RealtimeAuthMode {
    pub fn requires_key(self) -> bool {
        self != Self::Headers
    }
}

/// A missing setting uses the normal default. Unreadable settings cannot
/// establish readiness, even if a key is present.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoredRealtimeAuthMode {
    Valid(RealtimeAuthMode),
    InvalidOptions,
}

impl Default for StoredRealtimeAuthMode {
    fn default() -> Self {
        Self::Valid(RealtimeAuthMode::default())
    }
}

impl StoredRealtimeAuthMode {
    pub fn is_ready(self, has_key: bool) -> bool {
        matches!(self, Self::Valid(mode) if has_key || !mode.requires_key())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelSummary {
    pub id: String,
    pub name: String,
    pub provider_type: String,
    pub enabled: bool,
    pub order: u32,
    pub last_test: Option<ChannelTestSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelTestSummary {
    pub ok: bool,
    pub latency_ms: Option<u32>,
    pub at: i64,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderBinding {
    pub channel_id: String,
    pub provider_type: String,
}

/// A deletion confirms the displayed name as well as the provider binding.
/// Ordering, enablement and test results do not change that identity.
pub fn channel_matches(row: &ChannelSummary, expected: &ChannelSummary) -> bool {
    row.id == expected.id
        && row.provider_type == expected.provider_type
        && row.name == expected.name
}

impl ProviderBinding {
    pub fn matches(&self, channel: &ChannelSummary) -> bool {
        self.channel_id == channel.id && self.provider_type == channel.provider_type
    }
}

impl From<&ChannelSummary> for ProviderBinding {
    fn from(channel: &ChannelSummary) -> Self {
        Self {
            channel_id: channel.id.clone(),
            provider_type: channel.provider_type.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selection {
    Active(ProviderBinding),
    /// The former protocol can allow a host-local fallback, never a request on this channel.
    Disabled {
        provider_type: String,
    },
    Unconfigured,
}

impl Selection {
    pub fn resolve(channels: &[ChannelSummary], legacy: &str, preference: &str) -> Self {
        if let Some(channel) = first_enabled_channel(channels) {
            return Self::Active(channel.into());
        }
        if let Some(first) = channels.iter().min_by_key(|c| (c.order, &c.id)) {
            return Self::Disabled {
                provider_type: first.provider_type.clone(),
            };
        }
        let id = if legacy.trim().is_empty() {
            preference
        } else {
            legacy
        }
        .trim();
        if id.is_empty() {
            Self::Unconfigured
        } else {
            Self::Active(ProviderBinding {
                channel_id: id.into(),
                provider_type: id.into(),
            })
        }
    }

    pub fn channel_id(&self) -> &str {
        match self {
            Self::Active(binding) => &binding.channel_id,
            _ => "",
        }
    }

    pub fn provider_type(&self) -> &str {
        match self {
            Self::Active(binding) => &binding.provider_type,
            _ => "",
        }
    }
}

pub fn first_enabled_channel<'a>(
    channels: impl IntoIterator<Item = &'a ChannelSummary>,
) -> Option<&'a ChannelSummary> {
    channels
        .into_iter()
        .filter(|c| c.enabled)
        .min_by_key(|c| (c.order, &c.id))
}

/// Make an explicitly selected enabled row first without changing sibling order.
pub fn promote_channel(channels: &mut [ChannelSummary], id: &str) -> bool {
    normalize_channel_order(channels);
    let Some(position) = channels
        .iter()
        .position(|channel| channel.enabled && channel.id == id)
    else {
        return false;
    };
    channels[..=position].rotate_right(1);
    for (order, channel) in channels[..=position].iter_mut().enumerate() {
        channel.order = order as u32;
    }
    position != 0
}

pub fn normalize_channel_order(channels: &mut [ChannelSummary]) {
    channels.sort_by(|a, b| (!a.enabled, a.order, &a.id).cmp(&(!b.enabled, b.order, &b.id)));
    for (order, channel) in channels.iter_mut().enumerate() {
        channel.order = order as u32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_header_auth_can_be_ready_without_a_key() {
        use RealtimeAuthMode::*;
        use StoredRealtimeAuthMode::*;
        for (options, without_key, with_key) in [
            (StoredRealtimeAuthMode::default(), false, true),
            (Valid(Bearer), false, true),
            (Valid(ApiKey), false, true),
            (Valid(Headers), true, true),
            (InvalidOptions, false, false),
        ] {
            assert_eq!(options.is_ready(false), without_key, "{options:?}");
            assert_eq!(options.is_ready(true), with_key, "{options:?}");
        }
    }

    #[test]
    fn restored_priority_ties_have_one_winner_for_display_and_invocation() {
        let make = |id: &str, enabled| ChannelSummary {
            id: id.into(),
            name: String::new(),
            provider_type: "volcengine".into(),
            enabled,
            order: 0,
            last_test: None,
        };
        let mut channels = [make("z", true), make("a", false), make("b", true)];
        let selected = Selection::resolve(&channels, "z", "apple-speech");
        assert_eq!(selected.channel_id(), "b");
        assert_eq!(selected.provider_type(), "volcengine");
        normalize_channel_order(&mut channels);
        assert_eq!(channels[0].id, selected.channel_id());
        assert_eq!(Selection::resolve(&channels, "z", ""), selected);
        channels.iter_mut().for_each(|item| item.enabled = false);
        assert!(matches!(
            Selection::resolve(&channels, "z", "apple-speech"),
            Selection::Disabled { .. }
        ));
        assert_eq!(
            Selection::resolve(&[], " ", "apple-speech").channel_id(),
            "apple-speech"
        );
    }
}
