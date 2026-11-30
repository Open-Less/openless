//! Process-local microphone admission, independent of Android/JNI/UI objects.
//! This model validates trusted bridge receipts; it does NOT query the OS or
//! turn backend readiness/current IME/overlay permission into microphone rights.
//! The host binds the Core-reserved session before any engine/context await.
//! https://developer.android.com/develop/background-work/services/fgs/service-types#microphone
//! https://developer.android.com/develop/background-work/services/fgs/restrictions-bg-start#wiu-restrictions
use openless_core::{BackendError, BackendErrorCode, SessionId};
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

const MAX_START_TTL: Duration = Duration::from_secs(30);
const MAX_ADMISSIONS: usize = 256;
fn invalid(message: &str) -> BackendError {
    BackendError::new(BackendErrorCode::InvalidState, message)
}
fn denied(message: &str) -> BackendError {
    BackendError::new(BackendErrorCode::PermissionDenied, message)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CaptureOrigin {
    Main,
    Ime,
    Overlay,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AdmissionId(u64);
impl AdmissionId {
    pub fn from_raw(value: u64) -> Result<Self, BackendError> {
        if value == 0 || value > i64::MAX as u64 {
            return Err(invalid("invalid capture admission identity"));
        }
        Ok(Self(value))
    }
    pub fn raw(self) -> u64 {
        self.0
    }
}

/// Trusted lifecycle evidence, not an assertion inferred from JNI registration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnerEvidence {
    pub origin: CaptureOrigin,
    pub owner_generation: u64,
    pub target_epoch: u64,
    pub active: bool,
    pub visible_resumed: bool,
    pub window_attached: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserAction {
    pub origin: CaptureOrigin,
    pub request_id: u64,
    pub owner_generation: u64,
    pub target_epoch: u64,
    pub permission_epoch: u64,
    pub action_id: u64,
}
/// Only emit after microphone startForeground promotion actually succeeded.
/// An enqueued Intent, special-use service, permission bit or notification is
/// not this receipt. All fields must match the already-created user admission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PromotionReceipt {
    pub admission_id: AdmissionId,
    pub origin: CaptureOrigin,
    pub request_id: u64,
    pub owner_generation: u64,
    pub target_epoch: u64,
    pub permission_epoch: u64,
    pub service_generation: u64,
}
/// Fresh platform/lifecycle state supplied at the actual capture boundary.
/// These values are not obtained from this registry, and must not be copied
/// from its last successful state just to make authorization pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveEvidence {
    pub owner: OwnerEvidence,
    pub permission_epoch: u64,
    pub permission_granted: bool,
    pub promoted_service_generation: Option<u64>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeaseIdentity {
    pub admission_id: AdmissionId,
    pub origin: CaptureOrigin,
    pub request_id: u64,
    pub owner_generation: u64,
    pub target_epoch: u64,
    pub permission_epoch: u64,
    pub service_generation: Option<u64>,
    pub session_id: Option<SessionId>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RevokedLease {
    pub identity: LeaseIdentity,
    /// Ask Core to stop/cancel only this session. This is NOT a release permit.
    pub session_to_cancel: Option<SessionId>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReleasePermit {
    pub identity: LeaseIdentity,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReleaseDisposition {
    Confirmed(ReleasePermit),
    Quarantined {
        identity: LeaseIdentity,
        error: BackendError,
    },
}

struct OwnerState {
    evidence: OwnerEvidence,
    last_request: u64,
    last_action: u64,
}
struct Admission {
    id: AdmissionId,
    action: UserAction,
    expires: Instant,
    session: Option<SessionId>,
    promotion: Option<PromotionReceipt>,
    capture_started: bool,
    revoked: bool,
    settled: bool,
    quarantined: bool,
}
impl Admission {
    fn identity(&self) -> LeaseIdentity {
        LeaseIdentity {
            admission_id: self.id,
            origin: self.action.origin,
            request_id: self.action.request_id,
            owner_generation: self.action.owner_generation,
            target_epoch: self.action.target_epoch,
            permission_epoch: self.action.permission_epoch,
            service_generation: self.promotion.map(|p| p.service_generation),
            session_id: self.session,
        }
    }
    fn valid_start(&self, now: Instant) -> Result<(), BackendError> {
        if self.settled || self.revoked || self.quarantined {
            return Err(denied("capture admission was revoked or settled"));
        }
        if !self.capture_started && now >= self.expires {
            return Err(denied("capture admission expired"));
        }
        Ok(())
    }
}
struct State {
    next_id: u64,
    permission_epoch: u64,
    permission_granted: bool,
    permission_initialized: bool,
    owners: HashMap<CaptureOrigin, OwnerState>,
    admissions: HashMap<AdmissionId, Admission>,
    sessions: HashMap<SessionId, AdmissionId>,
    service: Option<(AdmissionId, u64)>,
    service_alive: bool,
    highest_service_generation: u64,
    quarantine: bool,
}
impl Default for State {
    fn default() -> Self {
        Self {
            next_id: 0,
            permission_epoch: 0,
            permission_granted: false,
            permission_initialized: false,
            owners: HashMap::new(),
            admissions: HashMap::new(),
            sessions: HashMap::new(),
            service: None,
            service_alive: false,
            highest_service_generation: 0,
            quarantine: false,
        }
    }
}
#[derive(Default)]
pub struct CaptureLeaseRegistry {
    state: Mutex<State>,
}
impl CaptureLeaseRegistry {
    pub fn new() -> Self {
        Self::default()
    }
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, State>, BackendError> {
        self.state
            .lock()
            .map_err(|_| invalid("capture registry lock poisoned"))
    }

    /// New permission epochs invalidate old requests, even after regrant. A
    /// permission prompt result never replays a consumed action automatically.
    pub fn set_permission(
        &self,
        epoch: u64,
        granted: bool,
    ) -> Result<Vec<RevokedLease>, BackendError> {
        if epoch > i64::MAX as u64 {
            return Err(invalid("permission epoch exceeds signed bridge range"));
        }
        let mut state = self.lock()?;
        if state.permission_initialized
            && (epoch < state.permission_epoch
                || (epoch == state.permission_epoch && granted != state.permission_granted))
        {
            return Err(invalid("stale or conflicting permission epoch"));
        }
        if state.permission_initialized && epoch == state.permission_epoch {
            return Ok(Vec::new());
        }
        state.permission_initialized = true;
        state.permission_epoch = epoch;
        state.permission_granted = granted;
        Ok(revoke_where(&mut state, |_| true))
    }

    pub fn set_owner(&self, evidence: OwnerEvidence) -> Result<Vec<RevokedLease>, BackendError> {
        if evidence.owner_generation == 0
            || evidence.owner_generation > i64::MAX as u64
            || evidence.target_epoch > i64::MAX as u64
        {
            return Err(invalid("owner generation must be positive"));
        }
        let mut state = self.lock()?;
        if let Some(old) = state.owners.get(&evidence.origin) {
            if evidence.owner_generation < old.evidence.owner_generation
                || (evidence.owner_generation == old.evidence.owner_generation
                    && evidence.target_epoch < old.evidence.target_epoch)
            {
                return Err(invalid("stale owner or target epoch"));
            }
        }
        let same_owner = state
            .owners
            .get(&evidence.origin)
            .is_some_and(|old| old.evidence.owner_generation == evidence.owner_generation);
        if same_owner {
            state.owners.get_mut(&evidence.origin).unwrap().evidence = evidence;
        } else {
            state.owners.insert(
                evidence.origin,
                OwnerState {
                    evidence,
                    last_request: 0,
                    last_action: 0,
                },
            );
        }
        let service = state.service;
        let service_alive = state.service_alive;
        Ok(revoke_where(&mut state, |a| {
            a.action.origin == evidence.origin
                && (a.action.owner_generation != evidence.owner_generation
                    || a.action.target_epoch != evidence.target_epoch
                    || !evidence.active
                    || (evidence.origin == CaptureOrigin::Overlay && !evidence.window_attached)
                    || (evidence.origin == CaptureOrigin::Main
                        && !evidence.visible_resumed
                        && !a.promotion.is_some_and(|p| {
                            service_alive && service == Some((a.id, p.service_generation))
                        })))
        }))
    }

    /// Must be called by a real user handler with fresh monotonic request/action
    /// identities. Failed permission/eligibility attempts still consume them.
    pub fn begin(
        &self,
        action: UserAction,
        now: Instant,
        ttl: Duration,
    ) -> Result<AdmissionId, BackendError> {
        if action.request_id == 0
            || action.action_id == 0
            || action.owner_generation == 0
            || [
                action.request_id,
                action.action_id,
                action.owner_generation,
                action.target_epoch,
                action.permission_epoch,
            ]
            .iter()
            .any(|v| *v > i64::MAX as u64)
        {
            return Err(invalid("invalid user capture identity"));
        }
        if ttl.is_zero() || ttl > MAX_START_TTL {
            return Err(invalid("capture admission ttl must be within 30 seconds"));
        }
        let mut state = self.lock()?;
        let owner = state
            .owners
            .get_mut(&action.origin)
            .ok_or_else(|| denied("capture owner is not registered"))?;
        if action.origin != owner.evidence.origin
            || action.owner_generation != owner.evidence.owner_generation
            || action.target_epoch != owner.evidence.target_epoch
        {
            return Err(denied("capture owner or target was replaced"));
        }
        if action.request_id <= owner.last_request || action.action_id <= owner.last_action {
            return Err(denied("capture request or action was already consumed"));
        }
        owner.last_request = action.request_id;
        owner.last_action = action.action_id;
        if state.quarantine {
            return Err(denied("microphone owner is quarantined"));
        }
        if !state.permission_granted || action.permission_epoch != state.permission_epoch {
            return Err(denied("microphone permission epoch is not live"));
        }
        let evidence = state.owners[&action.origin].evidence;
        if !evidence.active
            || (action.origin == CaptureOrigin::Main && !evidence.visible_resumed)
            || (action.origin == CaptureOrigin::Overlay && !evidence.window_attached)
        {
            return Err(denied("user capture source is not live"));
        }
        prune_settled(&mut state);
        if state.admissions.len() >= MAX_ADMISSIONS {
            return Err(invalid("too many pending capture admissions"));
        }
        let next = state
            .next_id
            .checked_add(1)
            .filter(|n| *n <= i64::MAX as u64)
            .ok_or_else(|| invalid("capture identity exhausted"))?;
        let id = AdmissionId(next);
        state.next_id = next;
        let expires = now
            .checked_add(ttl)
            .ok_or_else(|| invalid("capture deadline overflow"))?;
        state.admissions.insert(
            id,
            Admission {
                id,
                action,
                expires,
                session: None,
                promotion: None,
                capture_started: false,
                revoked: false,
                settled: false,
                quarantined: false,
            },
        );
        Ok(id)
    }

    pub fn promoted(&self, receipt: PromotionReceipt, now: Instant) -> Result<(), BackendError> {
        let mut state = self.lock()?;
        if state.quarantine {
            return Err(denied("microphone owner is quarantined"));
        }
        if receipt.service_generation == 0
            || receipt.service_generation > i64::MAX as u64
            || receipt.service_generation <= state.highest_service_generation
        {
            return Err(denied("stale microphone service generation"));
        }
        let a = state
            .admissions
            .get(&receipt.admission_id)
            .ok_or_else(|| denied("unknown capture admission"))?;
        a.valid_start(now)?;
        check_receipt(a, receipt)?;
        check_current(&state, a)?;
        if a.promotion.is_some() {
            return Err(denied("capture already has a promotion receipt"));
        }
        if state.service.is_some() {
            return Err(denied("previous microphone service lease is not released"));
        }
        state
            .admissions
            .get_mut(&receipt.admission_id)
            .unwrap()
            .promotion = Some(receipt);
        state.service = Some((receipt.admission_id, receipt.service_generation));
        state.service_alive = true;
        state.highest_service_generation = receipt.service_generation;
        Ok(())
    }

    /// Exactly one real Core reservation may bind. Never call this implicitly
    /// from authorize() when an unknown session reaches the recorder.
    pub fn bind(
        &self,
        id: AdmissionId,
        session: SessionId,
        now: Instant,
    ) -> Result<(), BackendError> {
        let mut state = self.lock()?;
        if state.sessions.contains_key(&session) {
            return Err(denied("Core session was already bound"));
        }
        if state
            .admissions
            .values()
            .any(|a| a.session.is_some() && !a.settled)
        {
            return Err(denied("previous capture is not released"));
        }
        let a = state
            .admissions
            .get(&id)
            .ok_or_else(|| denied("unknown capture admission"))?;
        a.valid_start(now)?;
        check_current(&state, a)?;
        if a.session.is_some() {
            return Err(denied("admission was already bound"));
        }
        let owner = state.owners[&a.action.origin].evidence;
        if !eligible(&state, a, owner, None) {
            return Err(denied(
                "capture lacks visible UI or actual microphone promotion",
            ));
        }
        if state.service.is_some_and(|(other, _)| other != id) {
            return Err(denied("microphone promotion belongs to another request"));
        }
        state.admissions.get_mut(&id).unwrap().session = Some(session);
        state.sessions.insert(session, id);
        Ok(())
    }

    /// Pure validation of an existing binding and fresh externally-observed
    /// state. It performs no platform actions and never auto-admits a session.
    pub fn authorize(
        &self,
        session: SessionId,
        now: Instant,
        live: LiveEvidence,
    ) -> Result<(), BackendError> {
        let state = self.lock()?;
        let id = state
            .sessions
            .get(&session)
            .ok_or_else(|| denied("Core capture session is not admitted"))?;
        let a = state
            .admissions
            .get(id)
            .ok_or_else(|| denied("capture admission disappeared"))?;
        a.valid_start(now)?;
        check_current(&state, a)?;
        check_owner(a.action, live.owner)?;
        if !live.permission_granted || live.permission_epoch != state.permission_epoch {
            return Err(denied("live microphone permission is absent or stale"));
        }
        if !eligible(
            &state,
            a,
            live.owner,
            Some(live.promoted_service_generation),
        ) {
            return Err(denied("live capture eligibility is absent"));
        }
        Ok(())
    }

    /// Call only from actual recorder/Core started acknowledgement, not from a
    /// void JNI spawn or queued service Intent. Start TTL then no longer limits
    /// a long recording; live authorization/revocation still applies.
    pub fn capture_started(&self, session: SessionId, now: Instant) -> Result<(), BackendError> {
        let mut state = self.lock()?;
        let id = *state
            .sessions
            .get(&session)
            .ok_or_else(|| denied("unknown started capture session"))?;
        let a = state.admissions.get(&id).unwrap();
        a.valid_start(now)?;
        check_current(&state, a)?;
        state.admissions.get_mut(&id).unwrap().capture_started = true;
        Ok(())
    }

    pub fn revoke_request(&self, id: AdmissionId) -> Result<Vec<RevokedLease>, BackendError> {
        let mut state = self.lock()?;
        if !state.admissions.contains_key(&id) {
            return Err(denied("unknown capture admission"));
        }
        Ok(revoke_where(&mut state, |a| a.id == id))
    }
    pub fn revoke_owner(
        &self,
        origin: CaptureOrigin,
        generation: u64,
    ) -> Result<Vec<RevokedLease>, BackendError> {
        let mut state = self.lock()?;
        if let Some(owner) = state.owners.get_mut(&origin) {
            if owner.evidence.owner_generation == generation {
                owner.evidence.active = false;
            }
        }
        Ok(revoke_where(&mut state, |a| {
            a.action.origin == origin && a.action.owner_generation == generation
        }))
    }
    /// Destruction is a revocation, NOT release confirmation. Keep the receipt
    /// until actual capture cleanup settles it; old service events do nothing.
    pub fn service_destroyed(&self, generation: u64) -> Result<Vec<RevokedLease>, BackendError> {
        let mut state = self.lock()?;
        let Some((id, current)) = state.service else {
            return Ok(Vec::new());
        };
        if current != generation {
            return Ok(Vec::new());
        }
        state.service_alive = false;
        Ok(revoke_where(&mut state, |a| a.id == id))
    }

    /// Exact recorder cleanup confirmation. Err is terminal quarantine; a later
    /// stale Ok cannot clear it or release another service/session owner.
    pub fn released(
        &self,
        session: SessionId,
        outcome: Result<(), BackendError>,
    ) -> Result<ReleaseDisposition, BackendError> {
        let mut state = self.lock()?;
        let id = *state
            .sessions
            .get(&session)
            .ok_or_else(|| denied("release belongs to an unknown Core session"))?;
        finish(&mut state, id, Some(session), outcome)
    }
    /// Only valid while Core has never bound this admission. The mutex prevents
    /// a concurrent reservation from binding after this safe no-capture settle.
    pub fn abandon_unbound(&self, id: AdmissionId) -> Result<ReleasePermit, BackendError> {
        let mut state = self.lock()?;
        let a = state
            .admissions
            .get(&id)
            .ok_or_else(|| denied("unknown capture admission"))?;
        if a.session.is_some() {
            return Err(denied("bound capture requires actual release confirmation"));
        }
        match finish(&mut state, id, None, Ok(()))? {
            ReleaseDisposition::Confirmed(p) => Ok(p),
            _ => unreachable!(),
        }
    }
    /// Trusted recorder-preflight outcome only: never use a generic Core error,
    /// timeout or cancellation as proof that no native resource was acquired.
    pub fn settle_start_without_native_capture(
        &self,
        id: AdmissionId,
        session: SessionId,
    ) -> Result<ReleasePermit, BackendError> {
        let mut state = self.lock()?;
        let a = state
            .admissions
            .get(&id)
            .ok_or_else(|| denied("unknown capture admission"))?;
        if a.session != Some(session) || a.capture_started {
            return Err(denied("no-capture outcome does not match pending start"));
        }
        match finish(&mut state, id, Some(session), Ok(()))? {
            ReleaseDisposition::Confirmed(p) => Ok(p),
            _ => unreachable!(),
        }
    }
    pub fn identity(&self, session: SessionId) -> Result<LeaseIdentity, BackendError> {
        let state = self.lock()?;
        let id = state
            .sessions
            .get(&session)
            .ok_or_else(|| denied("unknown Core session"))?;
        Ok(state.admissions[id].identity())
    }
    pub fn is_quarantined(&self) -> bool {
        self.state.lock().map_or(true, |s| s.quarantine)
    }
}
fn check_owner(action: UserAction, owner: OwnerEvidence) -> Result<(), BackendError> {
    if action.origin != owner.origin
        || action.owner_generation != owner.owner_generation
        || action.target_epoch != owner.target_epoch
        || !owner.active
    {
        return Err(denied("capture owner or target was replaced"));
    }
    Ok(())
}
fn check_current(state: &State, a: &Admission) -> Result<(), BackendError> {
    if state.quarantine {
        return Err(denied("microphone owner is quarantined"));
    }
    if !state.permission_granted || a.action.permission_epoch != state.permission_epoch {
        return Err(denied("capture permission was revoked"));
    }
    check_owner(
        a.action,
        state
            .owners
            .get(&a.action.origin)
            .ok_or_else(|| denied("capture owner missing"))?
            .evidence,
    )
}
fn eligible(
    state: &State,
    a: &Admission,
    owner: OwnerEvidence,
    fresh_service: Option<Option<u64>>,
) -> bool {
    if !owner.active || (owner.origin == CaptureOrigin::Overlay && !owner.window_attached) {
        return false;
    }
    if owner.origin == CaptureOrigin::Main && owner.visible_resumed {
        return true;
    }
    let Some(receipt) = a.promotion else {
        return false;
    };
    state.service_alive
        && state.service == Some((a.id, receipt.service_generation))
        && fresh_service.map_or(true, |live| live == Some(receipt.service_generation))
}
fn check_receipt(a: &Admission, p: PromotionReceipt) -> Result<(), BackendError> {
    if a.id != p.admission_id
        || a.action.origin != p.origin
        || a.action.request_id != p.request_id
        || a.action.owner_generation != p.owner_generation
        || a.action.target_epoch != p.target_epoch
        || a.action.permission_epoch != p.permission_epoch
    {
        return Err(denied("microphone promotion receipt identity mismatch"));
    }
    Ok(())
}
fn revoke_where(state: &mut State, predicate: impl Fn(&Admission) -> bool) -> Vec<RevokedLease> {
    state
        .admissions
        .values_mut()
        .filter_map(|a| {
            if !a.settled && !a.revoked && predicate(a) {
                a.revoked = true;
                Some(RevokedLease {
                    identity: a.identity(),
                    session_to_cancel: a.session,
                })
            } else {
                None
            }
        })
        .collect()
}
fn finish(
    state: &mut State,
    id: AdmissionId,
    session: Option<SessionId>,
    outcome: Result<(), BackendError>,
) -> Result<ReleaseDisposition, BackendError> {
    let a = state
        .admissions
        .get_mut(&id)
        .ok_or_else(|| denied("unknown release admission"))?;
    if a.session != session || a.settled || a.quarantined {
        return Err(denied("release identity is stale or already settled"));
    }
    let identity = a.identity();
    a.revoked = true;
    match outcome {
        Ok(()) => {
            a.settled = true;
            if state.service.is_some_and(|(owner, generation)| {
                owner == id && identity.service_generation == Some(generation)
            }) {
                state.service = None;
                state.service_alive = false;
            }
            Ok(ReleaseDisposition::Confirmed(ReleasePermit { identity }))
        }
        Err(error) => {
            a.quarantined = true;
            state.quarantine = true;
            Ok(ReleaseDisposition::Quarantined { identity, error })
        }
    }
}
fn prune_settled(state: &mut State) {
    if state.admissions.len() < MAX_ADMISSIONS {
        return;
    }
    let mut settled: Vec<_> = state
        .admissions
        .values()
        .filter(|a| a.settled)
        .map(|a| a.id)
        .collect();
    settled.sort_unstable();
    for id in settled.into_iter().take(MAX_ADMISSIONS / 2) {
        if let Some(a) = state.admissions.remove(&id) {
            if let Some(session) = a.session {
                state.sessions.remove(&session);
            }
        }
    }
}

#[cfg(test)]
#[path = "capture_lease/tests.rs"]
mod tests;
