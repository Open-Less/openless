//! Process-owned capture control. Fast controls perform bounded identity bookkeeping
//! only; Core operations run on the injected executor, never the Android UI thread.
use crate::capture_lease::*;
use futures_util::future::BoxFuture;
use openless_core::{
    ActiveRecording, AudioConsumer, AudioRecorder, BackendError, BackendErrorCode,
    DictationContext, DictationStartOptions, DictationStopOptions, OpenLessBackend,
    RecordingProgressSink, SessionId, TaskSpawner,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};

fn invalid(message: &str) -> BackendError {
    BackendError::new(BackendErrorCode::InvalidArgument, message)
}
fn denied(message: &str) -> BackendError {
    BackendError::new(BackendErrorCode::PermissionDenied, message)
}
fn number(v: &Value, key: &str, positive: bool) -> Result<u64, BackendError> {
    v[key]
        .as_u64()
        .filter(|n| *n <= i64::MAX as u64 && (!positive || *n > 0))
        .ok_or_else(|| invalid("invalid capture numeric identity"))
}
fn boolean(v: &Value, key: &str) -> Result<bool, BackendError> {
    v[key]
        .as_bool()
        .ok_or_else(|| invalid("missing capture lifecycle evidence"))
}
fn origin(v: &Value) -> Result<CaptureOrigin, BackendError> {
    match v["origin"].as_str() {
        Some("MAIN") => Ok(CaptureOrigin::Main),
        Some("IME") => Ok(CaptureOrigin::Ime),
        Some("OVERLAY") => Ok(CaptureOrigin::Overlay),
        _ => Err(invalid("invalid capture origin")),
    }
}
fn origin_name(o: CaptureOrigin) -> &'static str {
    match o {
        CaptureOrigin::Main => "MAIN",
        CaptureOrigin::Ime => "IME",
        CaptureOrigin::Overlay => "OVERLAY",
    }
}
fn session(v: &Value) -> Result<SessionId, BackendError> {
    let s = v["sessionId"]
        .as_str()
        .ok_or_else(|| invalid("missing capture session"))?;
    if s.len() > 64 {
        return Err(invalid("invalid capture session"));
    }
    serde_json::from_value(json!(s)).map_err(|_| invalid("invalid capture session"))
}
struct Entry {
    action: UserAction,
    deadline: Instant,
    claimed: Option<u64>,
    promoted: bool,
    session: Option<SessionId>,
    start_dispatched: bool,
    recorder_entered: bool,
    terminal: bool,
    end_requested: bool,
    cancel_requested: bool,
    replay: Vec<Value>,
}
#[derive(Default)]
struct State {
    permission: bool,
    permission_epoch: u64,
    owners: HashMap<CaptureOrigin, OwnerEvidence>,
    entries: HashMap<AdmissionId, Entry>,
}
type Emitter = Arc<dyn Fn(Value) + Send + Sync>;
pub struct CaptureHost {
    registry: CaptureLeaseRegistry,
    state: Mutex<State>,
    backend: Mutex<Option<Weak<OpenLessBackend>>>,
    spawner: Arc<dyn TaskSpawner>,
    emit: Emitter,
    recorder: Mutex<Option<Weak<crate::audio::NativeRecorder>>>,
}
impl CaptureHost {
    pub fn new(spawner: Arc<dyn TaskSpawner>) -> Arc<Self> {
        Self::with_emitter(
            spawner,
            Arc::new(|event| {
                let _ = crate::context::emit("capture:event", &event.to_string());
            }),
        )
    }
    fn with_emitter(spawner: Arc<dyn TaskSpawner>, emit: Emitter) -> Arc<Self> {
        Arc::new(Self {
            registry: CaptureLeaseRegistry::new(),
            state: Mutex::new(State::default()),
            backend: Mutex::new(None),
            spawner,
            emit,
            recorder: Mutex::new(None),
        })
    }
    pub fn attach_backend(&self, backend: Weak<OpenLessBackend>) -> Result<(), BackendError> {
        let mut slot = self
            .backend
            .lock()
            .map_err(|_| invalid("capture backend lock poisoned"))?;
        if slot.is_some() {
            return Err(invalid("capture backend already attached"));
        }
        *slot = Some(backend);
        Ok(())
    }
    fn backend(&self) -> Result<Arc<OpenLessBackend>, BackendError> {
        self.backend
            .lock()
            .map_err(|_| invalid("capture backend lock poisoned"))?
            .as_ref()
            .and_then(Weak::upgrade)
            .ok_or_else(|| invalid("capture backend unavailable"))
    }
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, State>, BackendError> {
        self.state
            .lock()
            .map_err(|_| invalid("capture control lock poisoned"))
    }
    fn tuple(id: AdmissionId, e: &Entry) -> Value {
        json!({"admissionId":id.raw(),"origin":origin_name(e.action.origin),"requestId":e.action.request_id,
            "ownerGeneration":e.action.owner_generation,"targetEpoch":e.action.target_epoch,"permissionEpoch":e.action.permission_epoch})
    }
    fn matches(id: AdmissionId, e: &Entry, v: &Value, lease: bool) -> bool {
        let request = Self::tuple(id, e);
        [
            "admissionId",
            "origin",
            "requestId",
            "ownerGeneration",
            "targetEpoch",
            "permissionEpoch",
        ]
        .iter()
        .all(|k| request[*k] == v[*k])
            && (!lease
                || e.claimed
                    .is_some_and(|g| v["serviceGeneration"].as_u64() == Some(g)))
    }
    fn launch_valid(state: &State, e: &Entry, now: Instant) -> bool {
        !e.terminal
            && !e.start_dispatched
            && now < e.deadline
            && state.permission
            && state.permission_epoch == e.action.permission_epoch
            && state.owners.get(&e.action.origin).is_some_and(|owner| {
                owner.active
                    && owner.owner_generation == e.action.owner_generation
                    && owner.target_epoch == e.action.target_epoch
                    && (owner.origin != CaptureOrigin::Main || owner.visible_resumed)
                    && (owner.origin != CaptureOrigin::Overlay || owner.window_attached)
            })
    }
    fn event(state: &mut State, id: AdmissionId, kind: &str) -> Option<Value> {
        let e = state.entries.get_mut(&id)?;
        let generation = e.claimed?;
        let mut value = Self::tuple(id, e);
        value["serviceGeneration"] = json!(generation);
        value["kind"] = json!(kind);
        if let Some(sid) = e.session {
            value["sessionId"] = json!(sid);
        }
        if kind == "bound" {
            e.replay.retain(|v| v["kind"] != "bound");
            e.replay.insert(0, value.clone());
        } else {
            e.replay.retain(|v| v["kind"] == "bound");
            e.replay.push(value.clone());
        }
        Some(value)
    }
    fn publish(&self, event: Option<Value>) {
        if let Some(event) = event {
            // Never call Java/observers while holding registry/control locks.
            let emit = self.emit.clone();
            self.spawner.spawn(Box::pin(async move { emit(event) }));
        }
    }
    fn cancel_revoked(&self, revoked: Vec<RevokedLease>) {
        for item in revoked {
            if let Some(sid) = item.session_to_cancel {
                let _ = self.enqueue_end(sid, true);
            } else {
                let _ = self.abandon(item.identity.admission_id);
            }
        }
    }
    fn enqueue_end(&self, sid: SessionId, cancel: bool) -> Result<(), BackendError> {
        let backend = self.backend()?;
        self.spawner.spawn(Box::pin(async move {
            if cancel {
                let _ = backend.cancel_dictation(Some(sid)).await;
            } else {
                let _ = backend
                    .stop_dictation_session_with_options(
                        Some(sid),
                        DictationStopOptions::default(),
                        None,
                    )
                    .await;
            }
        }));
        Ok(())
    }
    /// Separate JNI entry point: no vault, network, file IO, Core startup or blocking
    /// executor wait may be added here. Inputs are trusted native lifecycle handlers,
    /// not proof that arbitrary Intent extras represent user authorization.
    pub fn control(&self, args: &Value) -> Result<Value, BackendError> {
        if !args.is_object() {
            return Err(invalid("capture control must be an object"));
        }
        let now = Instant::now();
        match args["op"]
            .as_str()
            .ok_or_else(|| invalid("missing capture operation"))?
        {
            "permission_snapshot" => {
                let s = self.lock()?;
                Ok(json!({"epoch":s.permission_epoch,"granted":s.permission}))
            }
            "set_permission" => {
                let epoch = number(args, "epoch", false)?;
                let granted = boolean(args, "granted")?;
                let revoked = {
                    let mut s = self.lock()?;
                    let r = self.registry.set_permission(epoch, granted)?;
                    s.permission_epoch = epoch;
                    s.permission = granted;
                    r
                };
                self.cancel_revoked(revoked);
                Ok(json!(true))
            }
            "set_owner" => {
                let owner = OwnerEvidence {
                    origin: origin(args)?,
                    owner_generation: number(args, "ownerGeneration", true)?,
                    target_epoch: number(args, "targetEpoch", false)?,
                    active: boolean(args, "active")?,
                    visible_resumed: boolean(args, "visibleResumed")?,
                    window_attached: boolean(args, "windowAttached")?,
                };
                let revoked = {
                    let mut s = self.lock()?;
                    let r = self.registry.set_owner(owner)?;
                    s.owners.insert(owner.origin, owner);
                    r
                };
                self.cancel_revoked(revoked);
                Ok(json!(true))
            }
            "begin" => {
                let action = UserAction {
                    origin: origin(args)?,
                    request_id: number(args, "requestId", true)?,
                    owner_generation: number(args, "ownerGeneration", true)?,
                    target_epoch: number(args, "targetEpoch", false)?,
                    permission_epoch: number(args, "permissionEpoch", false)?,
                    action_id: number(args, "actionId", true)?,
                };
                let ttl = Duration::from_millis(number(args, "ttlMs", true)?);
                let mut s = self.lock()?;
                if s.entries.len() >= 256 {
                    s.entries.retain(|_, e| !e.terminal);
                }
                if s.entries.len() >= 256 {
                    return Err(invalid("too many capture control requests"));
                }
                let id = self.registry.begin(action, now, ttl)?;
                let e = Entry {
                    action,
                    deadline: now
                        .checked_add(ttl)
                        .ok_or_else(|| invalid("capture deadline overflow"))?,
                    claimed: None,
                    promoted: false,
                    session: None,
                    start_dispatched: false,
                    recorder_entered: false,
                    terminal: false,
                    end_requested: false,
                    cancel_requested: false,
                    replay: Vec::new(),
                };
                let request = Self::tuple(id, &e);
                s.entries.insert(id, e);
                Ok(request)
            }
            "validate_launch" => {
                let id = AdmissionId::from_raw(number(args, "admissionId", true)?)?;
                let s = self.lock()?;
                Ok(json!(s
                    .entries
                    .get(&id)
                    .is_some_and(
                        |e| Self::matches(id, e, args, false) && Self::launch_valid(&s, e, now)
                    )))
            }
            "claim_service" => {
                let id = AdmissionId::from_raw(number(args, "admissionId", true)?)?;
                let generation = number(args, "serviceGeneration", true)?;
                let mut s = self.lock()?;
                let valid = s.entries.get(&id).is_some_and(|e| {
                    Self::matches(id, e, args, false)
                        && Self::launch_valid(&s, e, now)
                        && e.claimed.is_none()
                });
                if valid {
                    s.entries.get_mut(&id).unwrap().claimed = Some(generation);
                }
                Ok(json!(valid))
            }
            "promoted" => {
                let id = AdmissionId::from_raw(number(args, "admissionId", true)?)?;
                let mut s = self.lock()?;
                let e = s
                    .entries
                    .get(&id)
                    .ok_or_else(|| denied("unknown capture promotion"))?;
                if !Self::matches(id, e, args, true)
                    || !Self::launch_valid(&s, e, now)
                    || e.promoted
                {
                    return Ok(json!(false));
                }
                let a = e.action;
                let generation = e.claimed.unwrap();
                self.registry.promoted(
                    PromotionReceipt {
                        admission_id: id,
                        origin: a.origin,
                        request_id: a.request_id,
                        owner_generation: a.owner_generation,
                        target_epoch: a.target_epoch,
                        permission_epoch: a.permission_epoch,
                        service_generation: generation,
                    },
                    now,
                )?;
                s.entries.get_mut(&id).unwrap().promoted = true;
                Ok(json!(true))
            }
            "snapshot" => {
                let id = AdmissionId::from_raw(number(args, "admissionId", true)?)?;
                let s = self.lock()?;
                let e = s
                    .entries
                    .get(&id)
                    .ok_or_else(|| denied("unknown capture observer"))?;
                if !Self::matches(id, e, args, true) {
                    return Err(denied("capture observer identity mismatch"));
                }
                Ok(json!(e.replay))
            }
            "cancel_admission" => {
                let id = AdmissionId::from_raw(number(args, "admissionId", true)?)?;
                let sid = {
                    let mut s = self.lock()?;
                    let e = s
                        .entries
                        .get_mut(&id)
                        .ok_or_else(|| denied("unknown capture cancellation"))?;
                    if !Self::matches(id, e, args, false) {
                        return Err(denied("capture cancellation identity mismatch"));
                    }
                    e.cancel_requested = true;
                    e.end_requested = true;
                    e.session
                };
                if let Some(sid) = sid {
                    self.enqueue_end(sid, true)?;
                } else {
                    self.abandon(id)?;
                }
                Ok(json!(true))
            }
            "abandon" => {
                let id = AdmissionId::from_raw(number(args, "admissionId", true)?)?;
                {
                    let s = self.lock()?;
                    let e = s
                        .entries
                        .get(&id)
                        .ok_or_else(|| denied("unknown capture admission"))?;
                    if !Self::matches(id, e, args, false) {
                        return Err(denied("capture abandonment identity mismatch"));
                    }
                }
                self.abandon(id)?;
                Ok(json!(true))
            }
            "revoke_service" => {
                let id = AdmissionId::from_raw(number(args, "admissionId", true)?)?;
                let (revoked, unbound) = {
                    let mut s = self.lock()?;
                    let e = s
                        .entries
                        .get_mut(&id)
                        .ok_or_else(|| denied("unknown capture service"))?;
                    if !Self::matches(id, e, args, true) {
                        return Err(denied("capture service identity mismatch"));
                    }
                    e.promoted = false;
                    (
                        self.registry.service_destroyed(e.claimed.unwrap())?,
                        e.session.is_none(),
                    )
                };
                self.cancel_revoked(revoked);
                if unbound {
                    let _ = self.abandon(id);
                }
                Ok(json!(true))
            }
            "request_end" => {
                let id = AdmissionId::from_raw(number(args, "admissionId", true)?)?;
                let sid = session(args)?;
                let cancel = match args["action"].as_str() {
                    Some("STOP") => false,
                    Some("CANCEL") => true,
                    _ => return Err(invalid("invalid capture end action")),
                };
                {
                    let mut s = self.lock()?;
                    let e = s
                        .entries
                        .get_mut(&id)
                        .ok_or_else(|| denied("unknown capture end request"))?;
                    if !Self::matches(id, e, args, true)
                        || e.session != Some(sid)
                        || (cancel && e.cancel_requested)
                        || (!cancel && (e.terminal || e.end_requested))
                    {
                        return Ok(json!(false));
                    }
                    e.end_requested = true;
                    if cancel {
                        e.cancel_requested = true;
                    }
                }
                self.enqueue_end(sid, cancel)?;
                Ok(json!(true))
            }
            _ => Err(invalid("unsupported capture control operation")),
        }
    }
    fn abandon(&self, id: AdmissionId) -> Result<(), BackendError> {
        let event = {
            let mut s = self.lock()?;
            let e = s
                .entries
                .get(&id)
                .ok_or_else(|| denied("unknown capture admission"))?;
            if e.terminal {
                return Ok(());
            }
            self.registry.abandon_unbound(id)?;
            s.entries.get_mut(&id).unwrap().terminal = true;
            Self::event(&mut s, id, "unbound-retired")
        };
        self.publish(event);
        Ok(())
    }
    pub fn origin_for(&self, id: AdmissionId) -> Result<CaptureOrigin, BackendError> {
        self.lock()?
            .entries
            .get(&id)
            .map(|e| e.action.origin)
            .ok_or_else(|| denied("unknown capture origin"))
    }

    fn owned_session(&self, args: &Value) -> Result<SessionId, BackendError> {
        let id = AdmissionId::from_raw(number(args, "admissionId", true)?)?;
        let sid = session(args)?;
        let s = self.lock()?;
        let e = s
            .entries
            .get(&id)
            .ok_or_else(|| denied("unknown capture operation"))?;
        if !Self::matches(id, e, args, true) || e.session != Some(sid) {
            return Err(denied("capture operation identity mismatch"));
        }
        let owner = s
            .owners
            .get(&e.action.origin)
            .ok_or_else(|| denied("capture owner unavailable"))?;
        if !owner.active
            || owner.owner_generation != e.action.owner_generation
            || owner.target_epoch != e.action.target_epoch
            || !s.permission
            || s.permission_epoch != e.action.permission_epoch
            || e.cancel_requested
            || (e.action.origin == CaptureOrigin::Overlay && !owner.window_attached)
        {
            return Err(denied("capture producer operation was revoked"));
        }
        Ok(sid)
    }
    pub async fn finish(&self, args: &Value) -> Result<Value, BackendError> {
        let sid = self.owned_session(args)?;
        let flag = |key: &str| -> Result<Option<bool>, BackendError> {
            match args.get(key) {
                None => Ok(None),
                Some(v) => v
                    .as_bool()
                    .map(Some)
                    .ok_or_else(|| invalid("capture options must be booleans")),
            }
        };
        let options = DictationStopOptions {
            raw_requested: flag("raw")?,
            quick_note: flag("quickNote")?,
            translation_requested: flag("translation")?,
        };
        let result = self
            .backend()?
            .stop_dictation_session_with_options(Some(sid), options, None)
            .await?;
        serde_json::to_value(result).map_err(|_| invalid("cannot encode capture result"))
    }
    pub fn previous_style(&self, args: &Value) -> Result<Value, BackendError> {
        self.owned_session(args)?;
        serde_json::to_value(self.backend()?.activate_previous_style_pack()?)
            .map_err(|_| invalid("cannot encode style result"))
    }

    pub fn cloud(&self, args: &Value) -> Result<Value, BackendError> {
        let sid = self.owned_session(args)?;
        self.backend()?
            .set_dictation_cloud_note(sid, boolean(args, "cloud")?)?;
        Ok(Value::Null)
    }

    pub fn feedback_request(&self, show: bool) -> Result<(), BackendError> {
        if show {
            let sid = self
                .backend()?
                .snapshot()
                .dictation
                .session_id
                .ok_or_else(|| denied("no reserved feedback session"))?;
            let state = self.lock()?;
            let entry = state
                .entries
                .values()
                .find(|e| e.session == Some(sid))
                .ok_or_else(|| denied("feedback session is not owned"))?;
            if !entry.promoted || entry.claimed.is_none() || entry.terminal {
                return Err(denied("native microphone notification is not promoted"));
            }
            // The service notification is already visible before its promotion
            // receipt. Binding updates that same actual notification via events.
            Ok(())
        } else {
            // A hide request is deferred to typed recorder cleanup; never remove
            // the only mic foreground service merely because Core went terminal.
            // Release events already retire the notification, or will do so.
            Ok(())
        }
    }

    fn authorize(&self, sid: SessionId) -> Result<(), BackendError> {
        let s = self.lock()?;
        let (_, e) = s
            .entries
            .iter()
            .find(|(_, e)| e.session == Some(sid))
            .ok_or_else(|| denied("unregistered capture session"))?;
        if e.terminal {
            return Err(denied("capture already settled"));
        }
        let owner = *s
            .owners
            .get(&e.action.origin)
            .ok_or_else(|| denied("capture source unavailable"))?;
        let live = LiveEvidence {
            owner,
            permission_epoch: s.permission_epoch,
            permission_granted: s.permission,
            promoted_service_generation: if e.promoted { e.claimed } else { None },
        };
        self.registry.authorize(sid, Instant::now(), live)
    }
    fn resource_result(&self, sid: SessionId, outcome: Result<(), BackendError>, unopened: bool) {
        let event = (|| -> Result<Option<Value>, BackendError> {
            let mut s = self.lock()?;
            let id = *s
                .entries
                .iter()
                .find(|(_, e)| e.session == Some(sid))
                .map(|(id, _)| id)
                .ok_or_else(|| denied("unknown capture cleanup"))?;
            if s.entries[&id].terminal {
                return Ok(None);
            }
            let kind = if unopened {
                self.registry.settle_start_without_native_capture(id, sid)?;
                "released"
            } else {
                match self.registry.released(sid, outcome)? {
                    ReleaseDisposition::Confirmed(_) => "released",
                    ReleaseDisposition::Quarantined { .. } => "quarantined",
                }
            };
            s.entries.get_mut(&id).unwrap().terminal = true;
            Ok(Self::event(&mut s, id, kind))
        })();
        if let Ok(event) = event {
            let confirmed = event.as_ref().is_some_and(|v| v["kind"] == "released");
            self.publish(event);
            if confirmed {
                if let Some(recorder) = self
                    .recorder
                    .lock()
                    .ok()
                    .and_then(|r| r.as_ref().and_then(Weak::upgrade))
                {
                    let _ = recorder.acknowledge_host_settled(sid);
                }
            }
        }
    }
    pub fn recorder(self: &Arc<Self>, root: PathBuf) -> Arc<dyn AudioRecorder> {
        let auth = self.clone();
        let fault = self.clone();
        let released = self.clone();
        let unopened = self.clone();
        let inner = crate::audio::make_recorder(
            root,
            Arc::new(move |id| auth.authorize(id)),
            Arc::new(move |id, error| {
                if let Ok(backend) = fault.backend() {
                    fault.spawner.spawn(Box::pin(async move {
                        let _ = backend.report_recording_fault(id, error).await;
                    }));
                }
            }),
            Arc::new(move |id, result| released.resource_result(id, result, false)),
            Arc::new(move |id| unopened.resource_result(id, Ok(()), true)),
        );
        *self
            .recorder
            .lock()
            .expect("capture recorder handle lock poisoned") = Some(Arc::downgrade(&inner));
        Arc::new(ObservedRecorder {
            inner,
            host: self.clone(),
        })
    }
    pub async fn start(
        self: &Arc<Self>,
        id: AdmissionId,
        options: DictationStartOptions,
    ) -> Result<SessionId, BackendError> {
        let backend = self.backend()?;
        {
            let mut s = self.lock()?;
            let e = s
                .entries
                .get_mut(&id)
                .ok_or_else(|| denied("unknown capture start"))?;
            if e.terminal || e.start_dispatched {
                return Err(denied("capture start already consumed"));
            }
            e.start_dispatched = true;
        }
        let result = backend
            .start_dictation_with_reservation_observer(options, |sid| {
                let event = {
                    let mut s = self.lock()?;
                    let e = s
                        .entries
                        .get(&id)
                        .ok_or_else(|| denied("capture start disappeared"))?;
                    if e.terminal {
                        return Err(denied("capture already retired"));
                    }
                    self.registry.bind(id, sid, Instant::now())?;
                    s.entries.get_mut(&id).unwrap().session = Some(sid);
                    Self::event(&mut s, id, "bound")
                };
                self.publish(event);
                Ok(())
            })
            .await;
        match result {
            Ok(sid) => {
                if let Err(error) = self.registry.capture_started(sid, Instant::now()) {
                    let _ = backend.cancel_dictation(Some(sid)).await;
                    return Err(error);
                }
                Ok(sid)
            }
            Err(error) => {
                let identity = {
                    let s = self.lock()?;
                    s.entries
                        .get(&id)
                        .map(|e| (e.session, e.recorder_entered, e.terminal))
                };
                if let Some((sid, false, false)) = identity {
                    if let Some(sid) = sid {
                        self.resource_result(sid, Ok(()), true);
                    } else {
                        let _ = self.abandon(id);
                    }
                }
                // Entered recorder must supply its own exact unopened or release
                // receipt. A generic provider/Core error is never release proof.
                Err(error)
            }
        }
    }
}
struct ObservedRecorder {
    inner: Arc<crate::audio::NativeRecorder>,
    host: Arc<CaptureHost>,
}
impl AudioRecorder for ObservedRecorder {
    fn start(
        &self,
        sid: SessionId,
        context: Arc<DictationContext>,
        consumer: Arc<dyn AudioConsumer>,
        progress: Arc<dyn RecordingProgressSink>,
    ) -> BoxFuture<'static, Result<Box<dyn ActiveRecording>, BackendError>> {
        let entered = (|| -> Result<(), BackendError> {
            let mut s = self.host.lock()?;
            let e = s
                .entries
                .values_mut()
                .find(|e| e.session == Some(sid))
                .ok_or_else(|| denied("recorder session not admitted"))?;
            if e.terminal || e.recorder_entered {
                return Err(denied("recorder start already consumed"));
            }
            e.recorder_entered = true;
            Ok(())
        })();
        if let Err(error) = entered {
            return Box::pin(async move { Err(error) });
        }
        let starting = self.inner.start(sid, context, consumer, progress);
        let host = self.host.clone();
        Box::pin(async move {
            let result = starting.await;
            if result
                .as_ref()
                .err()
                .is_some_and(crate::audio::NativeRecorder::rejected_before_attempt)
            {
                // This is the direct concrete adapter's pre-attempt result,
                // never a generic provider/Core failure or a timeout.
                host.resource_result(sid, Ok(()), true);
            }
            result
        })
    }
}
#[cfg(test)]
#[path = "capture_host/tests.rs"]
mod tests;
