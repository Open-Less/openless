//! A selection and a voice edit share the same original text and revision identity.

mod history;
pub mod intent;
pub mod preview;
mod text;
mod voice;

pub(crate) use text::SelectionService;
pub(crate) use voice::SelectionVoiceService;

use crate::types::SessionId;
use tokio::sync::watch;
use std::sync::Arc;

pub(crate) struct SelectionResources {
    pub(crate) config: Arc<crate::BackendConfig>,
    pub(crate) events: crate::events::BackendEventPublisher,
    pub(crate) preferences: Arc<crate::PreferencesStore>,
    pub(crate) inputs: Arc<crate::history::InputHistory>,
    pub(crate) correction_rules: Arc<crate::CorrectionRuleStore>,
    pub(crate) credential_store: Arc<dyn crate::credentials::CredentialStore>,
    pub(crate) style_packs: Arc<crate::StylePackStore>,
    pub(crate) usage_recorder: Option<Arc<crate::usage_ledger::UsageRecorder>>,
}

#[cfg(test)]
fn test_resources(data_dir: &std::path::Path) -> Arc<SelectionResources> {
    openless_adapters_storage::filesystem::install();
    let config = Arc::new(crate::BackendConfig {
        data_dir: data_dir.to_path_buf(),
        ..Default::default()
    });
    let repos = crate::BackendRepositories::open(data_dir, &config.platform_profile).unwrap();
    let events =
        crate::events::BackendEventPublisher::new(Arc::new(crate::events::EventBus::new(32)));
    let inputs = Arc::new(crate::history::InputHistory::new(
        repos.history,
        repos.activity,
        repos.vocabulary,
        Arc::new(crate::config::SystemClock),
        events.clone(),
    ));
    Arc::new(SelectionResources {
        config,
        events,
        inputs,
        preferences: repos.preferences,
        style_packs: repos.style_packs,
        correction_rules: repos.correction_rules,
        credential_store: Arc::new(crate::credentials::UnsupportedCredentialStore),
        usage_recorder: None,
    })
}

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
        Self::with_id(SessionId::new())
    }

    fn with_id(id: SessionId) -> (Self, RevisionClaim) {
        let (cancel_tx, cancelled) = watch::channel(false);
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
