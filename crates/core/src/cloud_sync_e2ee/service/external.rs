//! Single-device selection, consent and protected key lifetime for portable sync.
mod reconcile;
mod transfer;

use super::*;
use crate::cloud_sync_e2ee::{
    objects::{Objects, Read, StoreError},
    portable::{self, Image, LocalEdits},
    ExternalSyncConfig,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};

const BINDING: &str = "external-v1";

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    config: ExternalSyncConfig,
    vault: String,
    key: String,
    enabled: bool,
    remember: bool,
    epoch: u64,
    alternate: bool,
    last_success: Option<String>,
    revision: Option<Revision>,
    generation: Option<Revision>,
    version: Option<String>,
}

pub(super) struct Target {
    binding: Binding,
    store: Box<dyn Objects>,
    key: Option<Arc<DerivedKey>>,
    review: Option<Review>,
    retry_at: Option<Instant>,
    failures: u32,
    observed_generation: Option<Revision>,
    poll_from: Instant,
}

struct Review {
    token: String,
    generation: Revision,
    version: String,
    digest: String,
    conflicts: Vec<ExternalConflict>,
}

struct StopRequest<'a>(&'a AtomicU64);

impl Drop for StopRequest<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

enum Command {
    Configure(Box<ExternalSyncConfig>, SecretInput, bool, bool),
    UpdateCredentials(Box<ExternalSyncConfig>, SecretInput, bool),
    Unlock(SecretInput, bool),
    Sync,
    Resolve(String, portable::Decision),
    Enable(bool),
    Disconnect,
}

fn transport_error(failure: StoreError) -> BackendError {
    error(match failure {
        StoreError::Cancelled => "cancelled",
        StoreError::Invalid => "invalid_config",
        StoreError::Unauthorized => "unauthorized",
        StoreError::Conflict => "revision_conflict",
        StoreError::Unavailable => "transport_failed",
        StoreError::TooLarge => "payload_too_large",
        StoreError::Unsafe => "unsafe_target",
        StoreError::OutcomeUnknown => "outcome_unknown",
    })
}

fn now_ms() -> i64 {
    crate::timestamps::epoch_millis(jiff::Timestamp::now())
}

fn owner(identity: &str) -> String {
    format!("external-v1:{identity}")
}

impl Target {
    fn new(binding: Binding, store: Box<dyn Objects>) -> Self {
        Self {
            binding,
            store,
            key: None,
            review: None,
            failures: 0,
            observed_generation: None,
            poll_from: Instant::now(),
            retry_at: None,
        }
    }

    fn owner(&self) -> String {
        owner(self.store.identity())
    }

    fn scope(&self, device_id: String) -> SyncScope {
        SyncScope {
            service_origin: documents::OBJECT_ORIGIN.into(),
            owner_github_id: self.owner(),
            vault_id: self.binding.vault.clone(),
            key_id: self.binding.key.clone(),
            device_id,
        }
    }

    fn key(&self) -> SyncResult<Arc<DerivedKey>> {
        self.key.clone().ok_or_else(|| error("unlock_required"))
    }

    fn status(&self) -> ExternalSyncStatus {
        ExternalSyncStatus {
            provider: Some(self.binding.config.provider),
            enabled: self.binding.enabled,
            locked: self.key.is_none(),
            remembered: self.binding.remember,
            last_success: self.binding.last_success.clone(),
            revision: self.binding.revision.map(|v| v.as_str().to_owned()),
            review: self.review.as_ref().map(|v| v.token.clone()),
            conflicts: self
                .review
                .as_ref()
                .map(|v| v.conflicts.clone())
                .unwrap_or_default(),
            ..Default::default()
        }
    }
}

impl EncryptedSyncService {
    #[cfg(test)]
    pub(crate) fn set_external_timing_for_test(&self, poll: Duration, retry: Duration) {
        self.0.external_timing.set((poll, retry)).unwrap();
    }

    #[cfg(test)]
    pub(crate) async fn wait_external_idle_for_test(&self) {
        tokio::time::timeout(Duration::from_secs(15), self.0.external_idle.notified())
            .await
            .unwrap();
    }

    #[cfg(test)]
    pub(crate) async fn hold_external_for_test(&self, backoff: bool) -> impl Drop + '_ {
        let mut runtime = self.0.runtime.lock().await;
        let target = runtime.external.as_mut().unwrap();
        target.binding.last_success = None;
        target.retry_at = backoff.then(|| Instant::now() + Duration::from_secs(60));
        runtime
    }

    #[cfg(test)]
    pub(crate) async fn consume_foreground_for_test(&self) {
        self.0.external_foreground.notified().await;
        self.handle_external_foreground().await;
    }

    #[cfg(test)]
    pub(crate) fn external_running_for_test(&self) -> bool {
        self.check_external_running().is_ok()
    }

    fn external_timing(&self) -> (Duration, Duration) {
        #[cfg(test)]
        if let Some(timing) = self.0.external_timing.get() {
            return *timing;
        }
        (Duration::from_secs(180), Duration::from_secs(15))
    }

    pub(crate) fn external_foreground(&self) {
        self.0.external_foreground.notify_one();
    }

    pub(super) async fn handle_external_foreground(&self) {
        let mut runtime = self.0.runtime.lock().await;
        let Some(target) = runtime.external.as_ref() else {
            return;
        };
        if target.binding.enabled
            && target.review.is_none()
            && target.key.is_some()
            && target.retry_at.is_none_or(|at| at <= Instant::now())
            && target
                .binding
                .last_success
                .as_deref()
                .and_then(crate::timestamps::parse_timestamp)
                .is_none_or(|last| {
                    now_ms().saturating_sub(crate::timestamps::epoch_millis(last)) >= 15_000
                })
        {
            self.auto_external(&mut runtime).await;
        }
    }

    pub(super) async fn external_poll(&self) {
        let delay = {
            let runtime = self.0.runtime.lock().await;
            runtime.external.as_ref().and_then(|target| {
                if self.0.quarantined.load(Ordering::Acquire)
                    || runtime.settings.enabled
                    || target.binding.epoch != runtime.settings.local_image_epoch
                    || !target.binding.enabled
                    || target.review.is_some()
                    || (target.key.is_none() && !target.binding.remember)
                {
                    return None;
                }
                // Rebuilding select after unrelated changes must not defer a due pull.
                let due = target
                    .retry_at
                    .unwrap_or_else(|| target.poll_from + self.external_timing().0);
                Some(due.saturating_duration_since(Instant::now()))
            })
        };
        match delay {
            Some(delay) => tokio::time::sleep(delay).await,
            None => {
                #[cfg(test)]
                self.0.external_idle.notify_one();
                std::future::pending::<()>().await
            }
        }
    }

    pub(crate) fn external_status(&self) -> ExternalSyncStatus {
        self.0
            .external_status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub(super) fn publish_external(
        &self,
        runtime: &Runtime,
        busy: bool,
        failure: Option<&BackendError>,
    ) -> ExternalSyncStatus {
        let mut status = runtime
            .external
            .as_ref()
            .map(Target::status)
            .unwrap_or_default();
        status.busy = busy;
        // Backend errors carry stable reason codes. Transport errors, URLs and secrets are never surfaced.
        status.error = failure.map(|v| {
            v.details
                .as_ref()
                .and_then(|d| d.get("reason"))
                .and_then(|r| r.as_str())
                .filter(|s| s.len() < 96 && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
                .unwrap_or("sync_failed")
                .to_owned()
        });
        let mut live = self
            .0
            .external_status
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if *live != status {
            *live = status.clone();
            drop(live);
            self.update(|_| {});
        }
        status
    }

    pub(super) fn require_no_external(&self, runtime: &Runtime) -> SyncResult<()> {
        if runtime.external.is_some() {
            Err(error("external_sync_active"))
        } else {
            Ok(())
        }
    }

    async fn require_no_official(&self, runtime: &Runtime) -> SyncResult<()> {
        if runtime.settings.enabled
            || runtime.preview.is_some()
            || self.status().pending_operation_id.is_some()
            || (runtime.settings.owner_id.is_some()
                && self
                    .0
                    .local
                    .read::<Pending>(&self.image_owner(runtime)?, "pending")
                    .await?
                    .is_some())
        {
            return Err(error("official_sync_active"));
        }
        Ok(())
    }

    pub(super) async fn load_external(&self, runtime: &mut Runtime) -> SyncResult<()> {
        if runtime.external.is_some() {
            return Ok(());
        }
        let Some(binding) = self.0.local.read::<Binding>("device", BINDING).await? else {
            return Ok(());
        };
        let store = (self.0.objects)(&binding.config).map_err(transport_error)?;
        let mut target = Target::new(binding, store);
        let scope = target.scope(self.0.data.device().id.clone());
        documents::validate_scope(&scope).map_err(document_error)?;
        if target.binding.epoch != runtime.settings.local_image_epoch {
            // Interrupted repair or an older client left the old image attached.
            self.retire_external(&target).await?;
            self.publish_external(runtime, false, None);
            return Ok(());
        }
        if runtime.settings.enabled {
            target.binding.enabled = false;
            target.binding.remember = false;
        }
        runtime.external = Some(target);
        self.publish_external(runtime, false, None);
        self.0.external_schedule.notify_one();
        Ok(())
    }

    async fn save_binding(&self, binding: &Binding) -> SyncResult<()> {
        self.0.local.write("device", BINDING, binding.clone()).await
    }

    pub(crate) async fn external_configure(
        &self,
        config: ExternalSyncConfig,
        password: String,
        remember: bool,
        consent: bool,
    ) -> SyncResult<ExternalSyncStatus> {
        self.external_command(Command::Configure(
            Box::new(config),
            SecretInput::new(password),
            remember,
            consent,
        ))
        .await
    }
    pub(crate) async fn external_update_credentials(
        &self,
        config: ExternalSyncConfig,
        password: String,
        remember: bool,
        consent: bool,
    ) -> SyncResult<ExternalSyncStatus> {
        let input = SecretInput::new(password);
        if !consent {
            return Err(error("consent_required"));
        }
        self.external_command(Command::UpdateCredentials(
            Box::new(config),
            input,
            remember,
        ))
        .await
    }

    pub(crate) async fn external_unlock(
        &self,
        password: String,
        remember: bool,
    ) -> SyncResult<ExternalSyncStatus> {
        self.external_command(Command::Unlock(SecretInput::new(password), remember))
            .await
    }
    pub(crate) async fn external_sync_now(&self) -> SyncResult<ExternalSyncStatus> {
        self.external_command(Command::Sync).await
    }
    pub(crate) async fn external_resolve(
        &self,
        review: String,
        choice: ExternalChoice,
    ) -> SyncResult<ExternalSyncStatus> {
        self.external_command(Command::Resolve(review, portable::Decision::All(choice)))
            .await
    }
    pub(crate) async fn external_resolve_items(
        &self,
        review: String,
        choices: BTreeMap<String, ExternalChoice>,
    ) -> SyncResult<ExternalSyncStatus> {
        self.external_command(Command::Resolve(review, portable::Decision::Items(choices)))
            .await
    }

    pub(crate) async fn external_set_enabled(
        &self,
        enabled: bool,
    ) -> SyncResult<ExternalSyncStatus> {
        self.external_command(Command::Enable(enabled)).await
    }
    pub(crate) async fn external_disconnect(&self) -> SyncResult<ExternalSyncStatus> {
        self.external_command(Command::Disconnect).await
    }

    async fn external_command(&self, command: Command) -> SyncResult<ExternalSyncStatus> {
        let stop = matches!(command, Command::Enable(false) | Command::Disconnect).then(|| {
            self.0.external_stops.fetch_add(1, Ordering::AcqRel);
            StopRequest(&self.0.external_stops)
        });
        let mut runtime = if stop.is_some() {
            self.0.runtime.lock().await
        } else {
            self.0.runtime.try_lock().map_err(|_| error("busy"))?
        };
        if self.0.shutdown.load(Ordering::Acquire) {
            return Err(error("cancelled"));
        }
        if self.0.quarantined.load(Ordering::Acquire) {
            return Err(error("recovery_required"));
        }
        self.initialize(&mut runtime).await?;
        self.publish_external(&runtime, true, None);
        let result = self.apply_external(&mut runtime, command).await;
        if result.is_ok() {
            if let Some(target) = runtime.external.as_mut() {
                target.poll_from = Instant::now();
                target.retry_at = None;
                target.failures = 0;
            }
        }
        let status = self.publish_external(&runtime, false, result.as_ref().err());
        // A manual unlock or a resolved review changes the timer even without a local edit.
        self.0.external_schedule.notify_one();
        result.map(|()| status)
    }

    async fn apply_external(&self, runtime: &mut Runtime, command: Command) -> SyncResult<()> {
        if let Command::Configure(config, input, remember, consent) = command {
            if !consent {
                return Err(error("consent_required"));
            }
            self.require_no_external(runtime)?;
            self.require_no_official(runtime).await?;
            return self
                .configure_target(runtime, *config, input, remember)
                .await;
        }
        if !matches!(command, Command::Disconnect | Command::Enable(false)) {
            self.require_no_official(runtime).await?;
        }
        let target = runtime
            .external
            .as_mut()
            .ok_or_else(|| error("external_not_configured"))?;
        if matches!(command, Command::Disconnect) {
            // Persist suspension before revoking the credential. A crash cannot restart a transfer.
            self.pause_target(target).await?;
            let id = target.owner();
            if let Some(proposal) = self
                .0
                .local
                .read::<transfer::Proposal>(&id, "pending")
                .await?
            {
                if !proposal.can_discard() {
                    return Err(error("outcome_unknown"));
                }
                self.0.local.remove(&id, "pending").await?;
            }
            self.0
                .local
                .forget(&target.owner(), &target.binding.vault, &target.binding.key)
                .await?;
            self.0.local.remove("device", BINDING).await?;
            runtime.external = None;
            return Ok(());
        }
        if let Command::Enable(false) = command {
            return self.pause_target(target).await;
        }
        if target.binding.epoch != runtime.settings.local_image_epoch {
            return Err(error("recovery_required"));
        }
        // A stale credential sheet must never create a new target after disconnect.
        if let Command::UpdateCredentials(config, input, remember) = command {
            if target.binding.enabled {
                return Err(error("external_sync_active"));
            }
            return self
                .replace_external_credentials(target, *config, input, remember)
                .await;
        }
        if let Command::Enable(true) = command {
            let mut binding = target.binding.clone();
            binding.enabled = true;
            self.save_binding(&binding).await?;
            target.binding = binding;
            target.retry_at = None;
            self.0.wake.notify_one();
            return Ok(());
        }
        if let Command::Unlock(input, remember) = command {
            self.unlock_target(target, input, remember).await?;
            if !target.binding.enabled {
                return Ok(());
            }
            return self.replicate(target, None).await;
        }
        if !target.binding.enabled {
            return Err(error("sync_disabled"));
        }
        let approval = match command {
            Command::Resolve(token, side) => Some((token, side)),
            _ => None,
        };
        self.replicate(target, approval).await
    }

    async fn pause_target(&self, target: &mut Target) -> SyncResult<()> {
        let mut binding = target.binding.clone();
        binding.enabled = false;
        self.save_binding(&binding).await?;
        target.binding = binding;
        target.review = None;
        target.key = None;
        Ok(())
    }

    async fn retire_external(&self, target: &Target) -> SyncResult<()> {
        let owner = target.owner();
        if target.binding.remember {
            self.0
                .local
                .forget(&owner, &target.binding.vault, &target.binding.key)
                .await?;
        }
        self.0
            .local
            .isolate_external(&owner, target.binding.epoch, BINDING)
            .await
    }

    pub(super) async fn retire_repaired_external(&self, runtime: &mut Runtime) -> SyncResult<()> {
        if let Some(target) = runtime.external.as_ref() {
            self.retire_external(target).await?;
            runtime.external = None;
            self.publish_external(runtime, false, None);
            self.0.external_schedule.notify_one();
        }
        Ok(())
    }

    pub(super) async fn pause_external_for_repair(&self, runtime: &mut Runtime) -> SyncResult<()> {
        if let Some(target) = runtime.external.as_mut() {
            self.pause_target(target).await?;
            self.publish_external(runtime, false, None);
        }
        Ok(())
    }

    fn check_external_running(&self) -> SyncResult<()> {
        if self.0.external_stops.load(Ordering::Acquire) != 0
            || self.0.shutdown.load(Ordering::Acquire)
            || self.0.quarantined.load(Ordering::Acquire)
        {
            return Err(error("cancelled"));
        }
        Ok(())
    }

    pub(super) async fn auto_external(&self, runtime: &mut Runtime) {
        if self.check_external_running().is_err() || runtime.settings.enabled {
            return;
        }
        let Some(target) = runtime.external.as_mut() else {
            return;
        };
        if target.binding.epoch != runtime.settings.local_image_epoch {
            return;
        }
        let can_sync = target.binding.enabled
            && target.review.is_none()
            && (target.key.is_some() || target.binding.remember)
            && target.retry_at.is_none_or(|at| at <= Instant::now());
        let result = async {
            self.0.data.recover().await?;
            if can_sync {
                self.replicate(target, None).await
            } else {
                // Never advance the acknowledged head or bypass pending PUT recovery.
                let generation = self.0.data.generation()?;
                if target.observed_generation != Some(generation) {
                    self.observe_while_paused(target).await?;
                    target.observed_generation = Some(generation);
                }
                Ok(())
            }
        }
        .await;
        if !can_sync && result.is_ok() {
            return;
        }
        target.poll_from = Instant::now();
        if result.is_err() {
            target.failures = (target.failures + 1).min(6);
            target.retry_at = Some(
                Instant::now()
                    + (self.external_timing().1 * (1u32 << target.failures))
                        .min(Duration::from_secs(900)),
            );
        } else {
            target.failures = 0;
            target.retry_at = None;
        }
        self.publish_external(runtime, false, result.as_ref().err());
    }
}
