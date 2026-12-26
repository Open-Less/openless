//! Local-only one-time sync setup prompt check.
use super::*;
use crate::{CredentialStore, UserPreferences};

type Eligibility = Option<(UserPreferences, (Revision, u64))>;

impl EncryptedSyncService {
    pub(crate) async fn claim_setup_prompt(
        &self,
        credentials: Arc<dyn CredentialStore>,
        eligibility: impl Fn() -> SyncResult<Eligibility> + Send + Sync,
    ) -> SyncResult<bool> {
        let mut runtime = match self.0.runtime.try_lock() {
            Ok(runtime) => runtime,
            Err(_) => return Ok(false),
        };
        if self.0.shutdown.load(Ordering::Acquire) {
            return Ok(false);
        }
        let Some((preferences, stamp)) = eligibility()? else {
            return Ok(false);
        };
        self.initialize(&mut runtime).await?;
        if runtime.external.is_some() || runtime.settings.enabled || runtime.settings.prompted {
            return Ok(false);
        }
        let status = crate::provider_resolution::credentials_status(
            credentials.as_ref(),
            preferences.clone(),
        )
        .await?;
        if !status.setup_complete() {
            return Ok(false);
        }
        let Some((_, current)) = eligibility()? else {
            return Ok(false);
        };
        if current != stamp || self.0.shutdown.load(Ordering::Acquire) {
            return Ok(false);
        }
        let mut settings = runtime.settings.clone();
        settings.prompted = true;
        self.0
            .local
            .write("device", "client", settings.clone())
            .await?;
        runtime.settings = settings;
        Ok(true)
    }
}
