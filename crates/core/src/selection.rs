//! A selection and a voice edit share the same original text and revision identity.

mod history;
pub mod intent;
mod text;
mod voice;

pub(crate) use text::{SelectionService, SelectionServiceDependencies};
pub(crate) use voice::SelectionVoiceService;

use crate::types::SessionId;
use tokio::sync::watch;

/// Only the preview owns the cancellation sender. Taking the active revision
/// invalidates its id before a newer edit can be installed.
#[derive(Debug, Clone)]
struct ActiveRevision {
    id: SessionId,
    cancel_tx: watch::Sender<bool>,
}

struct RevisionClaim {
    id: SessionId,
    cancelled: watch::Receiver<bool>,
}

impl ActiveRevision {
    fn new() -> (Self, RevisionClaim) {
        let (cancel_tx, cancelled) = watch::channel(false);
        let id = SessionId::new();
        (Self { id, cancel_tx }, RevisionClaim { id, cancelled })
    }

    fn cancel(&self) {
        let _ = self.cancel_tx.send(true);
    }
}

impl RevisionClaim {
    async fn cancelled(&mut self) {
        while !*self.cancelled.borrow() {
            if self.cancelled.changed().await.is_err() {
                break;
            }
        }
    }
}
