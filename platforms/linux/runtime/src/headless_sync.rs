//! GPUI schedules its own work. A CLI-only process has no workspace to do so.
use openless_core::{
    sync::{SyncMode, SyncState, SyncStatus},
    BackendErrorCode, BackendEventKind as Event, EventRecvError, OpenLessBackend,
};
use std::{sync::Arc, time::Duration};
use tokio::{sync::Notify, time::Instant};

fn joined(status: &SyncStatus) -> bool {
    status.mode != SyncMode::Disabled
        && status.device_id.is_some()
        && status.remote_pin.is_some()
        && matches!(
            status.state,
            SyncState::Ready | SyncState::Conflict | SyncState::Error
        )
}

pub(super) async fn run(backend: Arc<OpenLessBackend>, resumed: Arc<Notify>) {
    let mut events = backend.subscribe();
    let mut deadline = None;
    let debounce = Duration::from_millis(900);
    loop {
        tokio::select! {
            _ = resumed.notified() => deadline = Some(Instant::now() + debounce),
            event = events.recv() => match event {
                Ok(event) => match event.kind {
                    Event::BackendStopping => return,
                    Event::PreferencesChanged(_) | Event::CredentialsChanged(_)
                    | Event::VocabularyChanged(_) | Event::HistoryChanged(_)
                    | Event::StylePacksChanged(_) => deadline = Some(Instant::now() + debounce),
                    _ => {}
                },
                Err(EventRecvError::Closed) => return,
                Err(EventRecvError::Lagged(_)) => deadline = Some(Instant::now() + debounce),
                Err(EventRecvError::Empty) => {}
            },
            _ = tokio::time::sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => {
                deadline = None;
                if openless_linux_host::session_lifecycle::capture_blocked() || backend.ensure_runtime_ready().is_err() {
                    continue;
                }
                let Ok(status) = backend.sync_status() else { continue };
                if status.state == SyncState::Syncing {
                    deadline = Some(Instant::now() + debounce);
                } else if joined(&status) {
                    if let Err(error) = backend.sync_now().await {
                        let delay = match error.message.as_str() {
                            "transport_failed" | "rate_limited" => Duration::from_secs(30),
                            _ if error.code == BackendErrorCode::Busy => Duration::from_secs(3),
                            _ => continue,
                        };
                        deadline = Some(Instant::now() + delay);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheduling_requires_an_unlocked_joined_vault() {
        let mut status = SyncStatus {
            mode: SyncMode::CustomWebDav,
            state: SyncState::Ready,
            ..Default::default()
        };
        assert!(!joined(&status));
        status.device_id = Some("device".into());
        assert!(!joined(&status));
        status.remote_pin = Some("pin".into());
        assert!(joined(&status));
        for state in [
            SyncState::Locked,
            SyncState::Revoked,
            SyncState::NeedsRecovery,
            SyncState::Unconfigured,
            SyncState::Syncing,
        ] {
            status.state = state;
            assert!(!joined(&status));
        }
        status.state = SyncState::Ready;
        status.mode = SyncMode::Disabled;
        assert!(!joined(&status));
    }
}
