//! Device authorization for the desktop account and official sync.
use super::{OAUTH_FLOW_CANCELLED, OAUTH_FLOW_DENIED, OAUTH_FLOW_EXPIRED};
use crate::domains::{OAuthDeviceFlow, OAuthPollResult};
use crate::{BackendError, BackendErrorCode, OpenLessBackend};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OAuthErrorKind {
    Expired,
    Denied,
    Cancelled,
    Other,
}

fn classify_oauth_error(message: &str) -> OAuthErrorKind {
    match message {
        "__EXPIRED__" | OAUTH_FLOW_EXPIRED => OAuthErrorKind::Expired,
        OAUTH_FLOW_DENIED => OAuthErrorKind::Denied,
        OAUTH_FLOW_CANCELLED => OAuthErrorKind::Cancelled,
        _ => OAuthErrorKind::Other,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum OAuthPhase {
    #[default]
    Idle,
    Starting,
    Waiting {
        flow: OAuthDeviceFlow,
        expires_at: Instant,
        remaining_secs: u64,
        interval_secs: u64,
    },
    Authorized {
        login: String,
    },
    Error {
        kind: OAuthErrorKind,
        message: String,
    },
}

impl OAuthPhase {
    fn error(message: String) -> Self {
        Self::Error {
            kind: classify_oauth_error(&message),
            message,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum PollStep {
    Ignore,
    Expired { cancel: Option<String> },
    Request(String),
}

#[derive(Debug, PartialEq, Eq)]
pub enum LoginUpdate {
    Ignore,
    Waiting,
    Authorized(String),
    Ended { cancel: Option<String> },
}

#[derive(Debug, PartialEq, Eq)]
pub enum CountdownTick {
    Ignore,
    Unchanged,
    Updated(u64),
    Expired { cancel: Option<String> },
}

#[derive(Default)]
struct Registration {
    cancelled: bool,
    flow_id: Option<String>,
}

/// The request can outlive its caller. Cancellation claims at most one exact flow ID.
#[derive(Default)]
pub struct OAuthAttempt(Mutex<Registration>);

impl OAuthAttempt {
    fn registration(&self) -> std::sync::MutexGuard<'_, Registration> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn register(&self, id: &str) -> bool {
        let mut registration = self.registration();
        if registration.cancelled {
            return false;
        }
        registration.flow_id = Some(id.to_owned());
        true
    }

    pub fn cancel(&self) -> Option<String> {
        let mut registration = self.registration();
        registration.cancelled = true;
        registration.flow_id.take()
    }

    pub fn is_cancelled(&self) -> bool {
        self.registration().cancelled
    }

    pub async fn start(&self, core: &OpenLessBackend) -> Result<OAuthDeviceFlow, BackendError> {
        let flow = core.github_start_device_flow().await?;
        if self.register(&flow.flow_id) {
            Ok(flow)
        } else {
            let _ = core.github_cancel_device_flow(Some(flow.flow_id)).await;
            Err(BackendError::new(
                BackendErrorCode::Cancelled,
                OAUTH_FLOW_CANCELLED,
            ))
        }
    }
}

#[derive(Default)]
pub struct OAuthState {
    generation: u64,
    phase: OAuthPhase,
    poll_in_flight: Option<String>,
    attempt: Option<Arc<OAuthAttempt>>,
}

impl OAuthState {
    pub fn phase(&self) -> &OAuthPhase {
        &self.phase
    }

    pub fn is_active(&self) -> bool {
        self.is_current(self.generation)
            && matches!(
                self.phase,
                OAuthPhase::Starting | OAuthPhase::Waiting { .. }
            )
    }

    pub fn is_current(&self, epoch: u64) -> bool {
        self.generation == epoch && self.attempt.as_ref().is_some_and(|a| !a.is_cancelled())
    }

    pub fn begin(&mut self) -> Option<(u64, Arc<OAuthAttempt>)> {
        if self.is_active() {
            return None;
        }
        self.generation = self.generation.wrapping_add(1);
        self.phase = OAuthPhase::Starting;
        self.poll_in_flight = None;
        let attempt = Arc::new(OAuthAttempt::default());
        self.attempt = Some(attempt.clone());
        Some((self.generation, attempt))
    }

    pub fn on_flow_started(&mut self, epoch: u64, flow: OAuthDeviceFlow, now: Instant) -> bool {
        if !self.is_current(epoch) || !matches!(self.phase, OAuthPhase::Starting) {
            return false;
        }
        let remaining_secs = flow.expires_in_secs.min(3600);
        if remaining_secs == 0 {
            self.phase = OAuthPhase::error(OAUTH_FLOW_EXPIRED.to_owned());
            self.attempt = None;
            return false;
        }
        self.phase = OAuthPhase::Waiting {
            interval_secs: flow.interval_secs.clamp(1, 60),
            flow,
            expires_at: now + Duration::from_secs(remaining_secs),
            remaining_secs,
        };
        true
    }

    pub fn on_start_failed(&mut self, epoch: u64, message: String) -> bool {
        if !self.is_current(epoch) || !matches!(self.phase, OAuthPhase::Starting) {
            return false;
        }
        self.attempt = None;
        self.phase = OAuthPhase::error(message);
        true
    }

    pub fn next_poll(&self, epoch: u64, now: Instant) -> Option<Duration> {
        if !self.is_current(epoch) {
            return None;
        }
        let OAuthPhase::Waiting {
            expires_at,
            interval_secs,
            ..
        } = &self.phase
        else {
            return None;
        };
        Some(Duration::from_secs(*interval_secs).min(expires_at.saturating_duration_since(now)))
    }

    fn finish(&mut self) -> Option<String> {
        self.poll_in_flight = None;
        self.attempt
            .take()
            .and_then(|a| a.registration().flow_id.take())
    }

    fn expire(&mut self) -> Option<String> {
        self.phase = OAuthPhase::error(OAUTH_FLOW_EXPIRED.to_owned());
        // An authorization already in flight can still win the expiry race.
        if self.poll_in_flight.is_none() {
            self.finish()
        } else {
            None
        }
    }

    pub fn tick_countdown(&mut self, epoch: u64, now: Instant) -> CountdownTick {
        if !self.is_current(epoch) {
            return CountdownTick::Ignore;
        }
        let OAuthPhase::Waiting {
            expires_at,
            remaining_secs,
            ..
        } = &mut self.phase
        else {
            return CountdownTick::Ignore;
        };
        let remaining = expires_at
            .saturating_duration_since(now)
            .as_millis()
            .div_ceil(1000) as u64;
        if remaining == 0 {
            return CountdownTick::Expired {
                cancel: self.expire(),
            };
        }
        if *remaining_secs == remaining {
            return CountdownTick::Unchanged;
        }
        *remaining_secs = remaining;
        CountdownTick::Updated(remaining)
    }

    pub fn begin_poll(&mut self, epoch: u64, now: Instant) -> PollStep {
        if !self.is_current(epoch) || self.poll_in_flight.is_some() {
            return PollStep::Ignore;
        }
        let OAuthPhase::Waiting {
            flow, expires_at, ..
        } = &self.phase
        else {
            return PollStep::Ignore;
        };
        if now >= *expires_at {
            return PollStep::Expired {
                cancel: self.expire(),
            };
        }
        let id = flow.flow_id.clone();
        self.poll_in_flight = Some(id.clone());
        PollStep::Request(id)
    }

    /// Closing a caller while polling must not revoke an authorization that already succeeded.
    pub fn cancel_after_poll(
        &mut self,
        epoch: u64,
        result: Result<OAuthPollResult, BackendError>,
    ) -> Option<String> {
        let id = self.cancel(epoch);
        if matches!(result, Ok(OAuthPollResult::Authorized { .. })) {
            None
        } else {
            id
        }
    }

    pub fn finish_poll(
        &mut self,
        epoch: u64,
        id: &str,
        result: Result<OAuthPollResult, BackendError>,
        now: Instant,
    ) -> LoginUpdate {
        if !self.is_current(epoch) || self.poll_in_flight.as_deref() != Some(id) {
            return LoginUpdate::Ignore;
        }
        self.poll_in_flight = None;
        let result = result.unwrap_or_else(|error| OAuthPollResult::Error {
            message: error.to_string(),
        });
        if let OAuthPollResult::Authorized { login } = result {
            self.finish();
            self.phase = OAuthPhase::Authorized {
                login: login.clone(),
            };
            return LoginUpdate::Authorized(login);
        }
        let OAuthPhase::Waiting {
            expires_at,
            interval_secs,
            ..
        } = &mut self.phase
        else {
            return LoginUpdate::Ended {
                cancel: self.finish(),
            };
        };
        if let OAuthPollResult::Error { message } = result {
            self.phase = OAuthPhase::error(message);
            return LoginUpdate::Ended {
                cancel: self.finish(),
            };
        }
        if now >= *expires_at {
            return LoginUpdate::Ended {
                cancel: self.expire(),
            };
        }
        if result == OAuthPollResult::SlowDown {
            *interval_secs = interval_secs.saturating_add(5).min(60);
        }
        LoginUpdate::Waiting
    }

    pub fn cancel(&mut self, epoch: u64) -> Option<String> {
        if self.generation != epoch {
            return None;
        }
        self.generation = self.generation.wrapping_add(1);
        self.phase = OAuthPhase::Idle;
        self.poll_in_flight = None;
        self.attempt.take().and_then(|a| a.cancel())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flow(id: &str, expires_in_secs: u64, interval_secs: u64) -> OAuthDeviceFlow {
        OAuthDeviceFlow {
            flow_id: id.into(),
            user_code: "ABCD-EFGH".into(),
            verification_uri: "https://github.com/login/device".into(),
            expires_in_secs,
            interval_secs,
        }
    }

    fn authorized() -> OAuthPollResult {
        OAuthPollResult::Authorized {
            login: "octocat".into(),
        }
    }

    #[test]
    fn oauth_state_blocks_reentry_preserves_countdown_and_handles_expiry_race() {
        let mut oauth = OAuthState::default();
        let (epoch, attempt) = oauth.begin().unwrap();
        assert!(oauth.is_active());
        assert!(oauth.begin().is_none());
        let t0 = Instant::now();
        assert!(attempt.register("f1"));
        assert!(oauth.on_flow_started(epoch, flow("f1", 900, 5), t0));
        assert!(oauth.begin().is_none());
        let later = t0 + Duration::from_secs(10);
        assert_eq!(
            oauth.tick_countdown(epoch, later),
            CountdownTick::Updated(890)
        );
        assert_eq!(oauth.tick_countdown(epoch, later), CountdownTick::Unchanged);
        assert_eq!(
            oauth.begin_poll(epoch, later),
            PollStep::Request("f1".into())
        );
        assert_eq!(
            oauth.finish_poll(epoch, "f1", Ok(OAuthPollResult::SlowDown), later),
            LoginUpdate::Waiting
        );
        assert_eq!(oauth.next_poll(epoch, later), Some(Duration::from_secs(10)));
        assert!(!oauth.on_start_failed(epoch.wrapping_sub(1), "stale".into()));
        assert_eq!(
            oauth.begin_poll(epoch, later),
            PollStep::Request("f1".into())
        );
        assert_eq!(
            oauth.finish_poll(epoch, "wrong-flow", Ok(authorized()), later),
            LoginUpdate::Ignore
        );
        assert!(oauth.is_active());
        let expiry = t0 + Duration::from_secs(900);
        assert_eq!(
            oauth.tick_countdown(epoch, expiry),
            CountdownTick::Expired { cancel: None }
        );
        assert!(!oauth.is_active());
        assert!(matches!(
            oauth.phase(),
            OAuthPhase::Error {
                kind: OAuthErrorKind::Expired,
                ..
            }
        ));
        assert_eq!(
            oauth.finish_poll(epoch, "f1", Ok(authorized()), expiry),
            LoginUpdate::Authorized("octocat".into())
        );
        assert_eq!(
            *oauth.phase(),
            OAuthPhase::Authorized {
                login: "octocat".into()
            }
        );
        assert!(!attempt.is_cancelled());
    }

    #[test]
    fn oauth_explicit_cancel_rejects_late_callbacks_and_isolates_next_attempt() {
        let mut oauth = OAuthState::default();
        let (epoch1, first) = oauth.begin().unwrap();
        let t0 = Instant::now();
        assert!(first.register("f1"));
        assert!(oauth.on_flow_started(epoch1, flow("f1", 600, 5), t0));
        assert_eq!(oauth.begin_poll(epoch1, t0), PollStep::Request("f1".into()));
        assert_eq!(oauth.cancel(epoch1), Some("f1".into()));
        assert!(first.is_cancelled());
        assert!(!oauth.is_active());
        assert_eq!(
            oauth.finish_poll(epoch1, "f1", Ok(authorized()), t0),
            LoginUpdate::Ignore
        );
        assert_eq!(oauth.cancel(epoch1), None);
        let (epoch2, second) = oauth.begin().unwrap();
        assert_ne!(epoch1, epoch2);
        assert!(!second.is_cancelled());
        assert!(!oauth.on_flow_started(epoch1, flow("late", 600, 5), t0));
        assert!(second.register("f2"));
        assert!(oauth.on_flow_started(epoch2, flow("f2", 600, 5), t0));
        assert_eq!(oauth.begin_poll(epoch2, t0), PollStep::Request("f2".into()));
        let denied = OAuthPollResult::Error {
            message: "GitHub authorization was denied".into(),
        };
        assert_eq!(
            oauth.finish_poll(epoch2, "f2", Ok(denied), t0),
            LoginUpdate::Ended {
                cancel: Some("f2".into())
            }
        );
        assert!(matches!(
            oauth.phase(),
            OAuthPhase::Error {
                kind: OAuthErrorKind::Denied,
                ..
            }
        ));
        assert!(!oauth.is_active());
        let (epoch3, _) = oauth.begin().unwrap();
        assert!(!oauth.on_flow_started(epoch3, flow("f3", 0, 5), t0));
        assert!(matches!(
            oauth.phase(),
            OAuthPhase::Error {
                kind: OAuthErrorKind::Expired,
                ..
            }
        ));
    }

    #[test]
    fn oauth_cancel_before_flow_id_marks_attempt_without_returning_wildcard_cancel() {
        let mut oauth = OAuthState::default();
        let (epoch, attempt) = oauth.begin().unwrap();
        assert_eq!(oauth.cancel(epoch), None);
        assert!(attempt.is_cancelled());
        assert!(!attempt.register("late-id"));
        assert!(!oauth.on_flow_started(epoch, flow("late-id", 600, 5), Instant::now()));
    }

    #[test]
    fn oauth_pending_after_expiry_releases_exact_flow_once() {
        let mut oauth = OAuthState::default();
        let (epoch, attempt) = oauth.begin().unwrap();
        let now = Instant::now();
        let expiry = now + Duration::from_secs(1);
        assert!(attempt.register("only"));
        assert!(oauth.on_flow_started(epoch, flow("only", 1, 1), now));
        assert_eq!(
            oauth.begin_poll(epoch, now),
            PollStep::Request("only".into())
        );
        assert_eq!(
            oauth.tick_countdown(epoch, expiry),
            CountdownTick::Expired { cancel: None }
        );
        assert_eq!(
            oauth.finish_poll(epoch, "only", Ok(OAuthPollResult::Pending), expiry),
            LoginUpdate::Ended {
                cancel: Some("only".into())
            }
        );
        assert_eq!(attempt.cancel(), None);
    }

    #[test]
    fn dropped_starts_and_expired_deadlines_never_poll_or_cancel_a_new_attempt() {
        let mut oauth = OAuthState::default();
        let (stale, dropped) = oauth.begin().unwrap();
        assert_eq!(dropped.cancel(), None);
        let (epoch, live) = oauth.begin().unwrap();
        assert!(live.register("next"));
        let now = Instant::now();
        assert!(oauth.on_flow_started(epoch, flow("next", 2, 5), now));
        assert_eq!(oauth.cancel(stale), None);
        assert_eq!(oauth.next_poll(epoch, now), Some(Duration::from_secs(2)));
        assert_eq!(
            oauth.begin_poll(epoch, now + Duration::from_secs(2)),
            PollStep::Expired {
                cancel: Some("next".into())
            }
        );
        assert_eq!(oauth.next_poll(epoch, now), None);
        assert_eq!(oauth.cancel(epoch), None);
    }

    #[test]
    fn provider_errors_keep_their_categories() {
        assert_eq!(classify_oauth_error("__EXPIRED__"), OAuthErrorKind::Expired);
        assert_eq!(
            classify_oauth_error(OAUTH_FLOW_EXPIRED),
            OAuthErrorKind::Expired
        );
        assert_eq!(
            classify_oauth_error("GitHub authorization was denied"),
            OAuthErrorKind::Denied
        );
        assert_eq!(
            classify_oauth_error(OAUTH_FLOW_CANCELLED),
            OAuthErrorKind::Cancelled
        );
        assert_eq!(classify_oauth_error("network down"), OAuthErrorKind::Other);
    }
}
