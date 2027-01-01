//! Desktop update policy and ports. Hosts verify, stage and install their own packages.
use crate::shared_types::UpdateChannel;
use futures_util::future::BoxFuture;
use std::{sync::Arc, time::Duration};

pub const INITIAL_CHECK_DELAY: Duration = Duration::from_secs(4);
pub const CHECK_INTERVAL: Duration = Duration::from_secs(3600);

pub type Finalize = Box<dyn FnOnce() -> anyhow::Result<()> + Send>;

pub trait Progress: Send + Sync {
    fn is_closed(&self) -> bool;
    fn report(&self, received: u64, total: Option<u64>);
}

pub trait Package: Send + Sync {
    fn prepare(&self, progress: Box<dyn Progress>) -> BoxFuture<'static, anyhow::Result<Finalize>>;
}

#[derive(Clone)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub package: Option<Arc<dyn Package>>,
}

#[derive(Clone, Copy)]
pub struct UpdateCheck {
    pub channel: UpdateChannel,
    pub background: bool,
}

impl UpdateCheck {
    pub fn current(self, automatic: bool, current_channel: UpdateChannel) -> bool {
        !self.background || (automatic && self.channel == current_channel)
    }

    pub fn can_offer(self, release: &Release) -> bool {
        !self.background || release.package.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_offers_require_a_current_channel_and_a_package() {
        let manual_release = Release {
            version: "1.2.3".into(),
            notes: String::new(),
            package: None,
        };
        let automatic = UpdateCheck {
            channel: UpdateChannel::Beta,
            background: true,
        };
        assert!(!automatic.current(false, UpdateChannel::Beta));
        assert!(!automatic.current(true, UpdateChannel::Stable));
        assert!(automatic.current(true, UpdateChannel::Beta));
        assert!(!automatic.can_offer(&manual_release));
        let manual = UpdateCheck {
            background: false,
            ..automatic
        };
        assert!(manual.current(false, UpdateChannel::Stable));
        assert!(manual.can_offer(&manual_release));
    }
}
