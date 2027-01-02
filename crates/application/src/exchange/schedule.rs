//! One scheduler per profile. The same writer and validated consent gate are
//! shared with foreground requests. All timers use the injected monotonic clock.
use super::setup::Setup;
use crate::{Core, Job, Outcome, facade::*};
use openless_sync_contract::*;
use std::sync::Arc;
use tokio::sync::watch;

const CHANGE_NS: u64 = 900_000_000;
const RETRY_NS: u64 = 30_000_000_000;
const REMOTE_NS: u64 = 60_000_000_000;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Cycle {
    Paused,
    Start,
    Idle,
    Retry,
}
impl Cycle {
    fn delay(self) -> u64 {
        match self {
            Self::Paused => u64::MAX,
            Self::Start => 0,
            Self::Idle => REMOTE_NS,
            Self::Retry => RETRY_NS,
        }
    }
    fn on_error(reason: SyncError) -> Self {
        match reason {
            SyncError::Busy | SyncError::Offline => Self::Retry,
            _ => Self::Paused,
        }
    }
}

enum Decision {
    Sleep,
    NoEdits,
    Run(Consent),
}
pub(super) struct Schedule {
    pub(super) reviewed: std::sync::Mutex<Option<Consent>>,
    control: watch::Sender<Cycle>,
    edited: watch::Sender<u64>,
}
impl Default for Schedule {
    fn default() -> Self {
        Self {
            reviewed: Default::default(),
            control: watch::channel(Cycle::Start).0,
            edited: watch::channel(0).0,
        }
    }
}

impl Core {
    pub(crate) fn local_change(&self) {
        self.exchange
            .schedule
            .edited
            .send_replace(self.ports.lifecycle.clock.monotonic().0);
    }

    fn projected_cycle(&self, on_ready: Cycle) -> Cycle {
        self.events.read(|state| match &state.sync {
            SyncState::Ready {
                recovery_pending: false,
                ..
            } => on_ready,
            SyncState::Paused(reason) => Cycle::on_error(*reason),
            _ => Cycle::Paused,
        })
    }

    pub(super) fn after_sync(&self, setup: &Setup, result: &Outcome, manual: bool) {
        let cycle = if setup.pending() {
            Cycle::Paused
        } else if let Err(OperationError::Sync(error)) = result {
            Cycle::on_error(*error)
        } else {
            self.projected_cycle(if manual { Cycle::Idle } else { Cycle::Start })
        };
        self.exchange.schedule.control.send_replace(cycle);
    }

    pub(crate) async fn schedule_sync(self: Arc<Self>) {
        let clock = &self.ports.lifecycle.clock;
        let mut control = self.exchange.schedule.control.subscribe();
        let mut edits = self.exchange.schedule.edited.subscribe();
        let mut cycle = *control.borrow_and_update();
        if cycle == Cycle::Start {
            cycle = self.projected_cycle(Cycle::Start)
        }
        let mut remote_at = clock.monotonic().0.saturating_add(cycle.delay());
        let mut local_at = None;
        loop {
            let deadline = local_at.unwrap_or(u64::MAX).min(remote_at);
            tokio::select! {
                biased;
                _ = control.changed() => {
                    cycle = *control.borrow_and_update();
                }
                _ = edits.changed(), if cycle == Cycle::Idle => {
                    local_at = Some(edits.borrow_and_update().saturating_add(CHANGE_NS));
                    continue;
                }
                _ = clock.sleep_until(MonotonicTick(deadline)), if cycle != Cycle::Paused => {
                    // Edits arriving during a transfer deliberately remain unseen
                    // until the next cycle so the frozen outbox cannot swallow them.
                    edits.borrow_and_update();
                    let local = deadline < remote_at;
                    let Some(next) = self.automatic(&control, local).await else {
                        local_at = None;
                        continue;
                    };
                    cycle = next;
                }
            }
            local_at = None;
            remote_at = clock.monotonic().0.saturating_add(cycle.delay());
        }
    }

    async fn automatic(&self, control: &watch::Receiver<Cycle>, local: bool) -> Option<Cycle> {
        let mut setup = self.exchange.sync.lock().await;
        let job = Job::new(self.id());
        let _active = self.exchange.running.automatic(&job);
        if setup.pending() || control.has_changed().unwrap_or(true) {
            return Some(Cycle::Paused);
        }
        let consent = match job.wait(self.automatic_consent(local)).await {
            Ok(Ok(Decision::Run(consent))) => consent,
            Ok(Ok(Decision::NoEdits)) => return None,
            Ok(Ok(Decision::Sleep)) => return Some(Cycle::Paused),
            Ok(Err(reason)) => {
                if matches!(
                    self.events.read(|s| s.sync.clone()),
                    SyncState::Ready { .. } | SyncState::Paused(_)
                ) {
                    self.sync_state(SyncState::Paused(reason));
                }
                return Some(Cycle::on_error(reason));
            }
            Err(_) => return Some(Cycle::Paused),
        };
        let command = SyncCommand::Perform(SyncOperation::Synchronize);
        let result = self
            .run_sync(&job, &mut setup, command, Some(&consent))
            .await;
        Some(match result {
            Ok(_) => self.projected_cycle(Cycle::Idle),
            Err(OperationError::Sync(error)) => Cycle::on_error(error),
            Err(_) => Cycle::Paused,
        })
    }

    async fn automatic_consent(&self, local: bool) -> Result<Decision, SyncError> {
        let engine = &self.ports.exchange.sync;
        let (revision, saved) = self.ports.exchange.sync_settings.load().await?;
        let SyncSettings::Accepted(consent) = saved else {
            return Err(SyncError::ConsentRequired);
        };
        if consent.0.disclosure != self.options.disclosure
            || self.exchange.schedule.reviewed.lock().unwrap().as_ref() != Some(&consent)
        {
            return Err(SyncError::ConsentRequired);
        }
        let state = engine.status().await?;
        let SyncState::Ready {
            consent: current,
            devices,
            recovery_pending: false,
        } = state
        else {
            if let SyncState::Paused(e) = state {
                return Err(e);
            }
            self.sync_state(state);
            return Ok(Decision::Sleep);
        };
        if current != consent {
            return Err(SyncError::ConsentRequired);
        }
        let details = engine.details().await?;
        if details.config.as_ref() != Some(&consent.0.config)
            || details.binding.is_some_and(|b| b.revision != revision)
        {
            return Err(SyncError::ConsentRequired);
        }
        if details.locked
            || details.login_required
            || matches!(consent.0.config.destination, Destination::Official)
                && details.account.is_none()
        {
            return Ok(Decision::Sleep);
        }
        // Pairing creates a local identity before the signed enrollment
        // arrives. Only membership in an authenticated epoch enables sync.
        let Some(local_id) = details.current_device else {
            return Ok(Decision::Sleep);
        };
        if devices.is_empty() || details.cleanup_pending || details.conflict_count > 0 {
            return Ok(Decision::Sleep);
        }
        if !devices.contains(&local_id) {
            return Err(SyncError::Revoked);
        }
        Ok(if local && details.pending_changes == 0 {
            Decision::NoEdits
        } else {
            Decision::Run(consent)
        })
    }
}
