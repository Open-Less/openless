//! Bounded multi-instance single-writer registry for Android/HarmonyOS native bridges.
//! Registry lock never covers actor execution. Per-actor try_lock rejects overlapping calls;
//! hosts queue/retry Busy externally, never wait for network/model work under these locks.
use crate::ime_host_bridge::{HostBridge, HostExecutor, Id};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, TryLockError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidCapacity,
    Limit,
    Exhausted,
    Destroyed,
    Busy,
    Poisoned,
    InvalidConfig,
}
type Slot<E> = Arc<Mutex<Option<HostBridge<E>>>>;
struct State<E: HostExecutor> {
    next: u64,
    slots: BTreeMap<u64, Slot<E>>,
    personal_dirs: BTreeMap<u64, std::path::PathBuf>,
}
pub struct ImeActorRegistry<E: HostExecutor + Send> {
    capacity: usize,
    state: Mutex<State<E>>,
}
impl<E: HostExecutor + Send> ImeActorRegistry<E> {
    pub fn new(capacity: usize) -> Result<Self, Error> {
        if !(1..=64).contains(&capacity) {
            return Err(Error::InvalidCapacity);
        }
        Ok(Self {
            capacity,
            state: Mutex::new(State {
                // A restart must not reuse persisted ack scopes from a prior process.
                next: (uuid::Uuid::new_v4().as_u128() as u64) & (u64::MAX >> 1),
                slots: BTreeMap::new(),
                personal_dirs: BTreeMap::new(),
            }),
        })
    }
    /// IDs/session IDs never reused during this registry's lifetime. Native wrappers keep
    /// their registry process-global; do not replace a live registry with a fresh counter.
    pub fn create(&self, dataset: u128, replica: u128, executor: E) -> Result<Id, Error> {
        self.create_with_assets(dataset, replica, executor, None)
    }
    pub(crate) fn create_with_assets(
        &self,
        dataset: u128,
        replica: u128,
        executor: E,
        assets: Option<&std::path::Path>,
    ) -> Result<Id, Error> {
        self.create_with_storage(dataset, replica, executor, assets, None)
    }
    pub fn create_with_storage(
        &self,
        dataset: u128,
        replica: u128,
        executor: E,
        assets: Option<&std::path::Path>,
        personal_dir: Option<&std::path::Path>,
    ) -> Result<Id, Error> {
        self.create_with_native_storage(dataset, replica, executor, assets, personal_dir, None)
    }
    /// Startup-only native decoder resources are independent of legacy TSV assets.
    pub fn create_with_native_storage(
        &self,
        dataset: u128,
        replica: u128,
        executor: E,
        assets: Option<&std::path::Path>,
        personal_dir: Option<&std::path::Path>,
        native_assets: Option<&std::path::Path>,
    ) -> Result<Id, Error> {
        let mut state = self.state.lock().map_err(|_| Error::Poisoned)?;
        // One persistent owner per directory; actors cannot race snapshot/WAL publication.
        if let Some(dir) = personal_dir {
            if !dir.is_absolute()
                || dir
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir))
            {
                return Err(Error::InvalidConfig);
            }
            if state.personal_dirs.values().any(|p| p == dir) {
                return Err(Error::Busy);
            }
        }
        if state.slots.len() == self.capacity {
            return Err(Error::Limit);
        }
        let id = state.next.checked_add(1).ok_or(Error::Exhausted)?;
        state.next = id;
        let mut bridge = HostBridge::new(Id(id), dataset, replica, executor)
            .map_err(|_| Error::InvalidConfig)?;
        if let Some(dir) = assets {
            bridge
                .load_lexicon_assets(dir)
                .map_err(|_| Error::InvalidConfig)?;
        }
        if let Some(dir) = native_assets {
            // Keep the actor usable when resources are absent. Queries report
            // native_unavailable and never authorize a legacy backend fallback.
            if let Err(error) = bridge.load_native_ime_assets(dir) {
                log::warn!("native IME resources unavailable: {error}");
            }
        }
        if let Some(dir) = personal_dir {
            bridge.configure_personal_storage(dir.to_path_buf());
            state.personal_dirs.insert(id, dir.to_path_buf());
        }
        state.slots.insert(id, Arc::new(Mutex::new(Some(bridge))));
        Ok(Id(id))
    }
    pub fn dispatch_json(&self, handle: Id, frame: &str) -> Result<String, Error> {
        self.dispatch_json_rebased(handle, frame, false)
    }
    pub fn dispatch_json_rebased(
        &self,
        handle: Id,
        frame: &str,
        revoked: bool,
    ) -> Result<String, Error> {
        let slot = self
            .state
            .lock()
            .map_err(|_| Error::Poisoned)?
            .slots
            .get(&handle.0)
            .cloned()
            .ok_or(Error::Destroyed)?;
        let mut actor = match slot.try_lock() {
            Ok(actor) => actor,
            Err(TryLockError::WouldBlock) => return Err(Error::Busy),
            Err(TryLockError::Poisoned(_)) => return Err(Error::Poisoned),
        };
        let bridge = actor.as_mut().ok_or(Error::Destroyed)?;
        if revoked {
            bridge.invalidate_native_context();
        }
        Ok(bridge.handle_json(frame))
    }
    /// Remove first, then wait ONLY for the bounded reducer currently executing. After this
    /// returns, even a dispatch that captured the old Arc sees None. Lifecycle destruction
    /// drains the personal writer; this must run off the key/UI dispatch path.
    pub fn destroy(&self, handle: Id) -> Result<(), Error> {
        let slot = self
            .state
            .lock()
            .map_err(|_| Error::Poisoned)?
            .slots
            .remove(&handle.0)
            .ok_or(Error::Destroyed)?;
        let (mut actor, poisoned) = match slot.lock() {
            Ok(actor) => (actor, false),
            Err(error) => (error.into_inner(), true),
        };
        let mut flush_failed = false;
        if let Some(mut bridge) = actor.take() {
            flush_failed = bridge.flush_personal().is_err();
            bridge.shutdown();
        }
        self.state
            .lock()
            .map_err(|_| Error::Poisoned)?
            .personal_dirs
            .remove(&handle.0);
        if poisoned {
            Err(Error::Poisoned)
        } else if flush_failed {
            Err(Error::Busy)
        } else {
            Ok(())
        }
    }
    pub fn rank_identity(&self, handle: Id) -> Result<serde_json::Value, Error> {
        let slot = self
            .state
            .lock()
            .map_err(|_| Error::Poisoned)?
            .slots
            .get(&handle.0)
            .cloned()
            .ok_or(Error::Destroyed)?;
        let actor = slot.try_lock().map_err(|e| match e {
            TryLockError::WouldBlock => Error::Busy,
            TryLockError::Poisoned(_) => Error::Poisoned,
        })?;
        Ok(actor.as_ref().ok_or(Error::Destroyed)?.rank_identity())
    }
    /// Explicit startup barrier, off the UI/key path and behind current field privacy.
    pub fn prepare_personal(&self, handle: Id) -> Result<(), Error> {
        let slot = self
            .state
            .lock()
            .map_err(|_| Error::Poisoned)?
            .slots
            .get(&handle.0)
            .cloned()
            .ok_or(Error::Destroyed)?;
        let mut actor = slot.lock().map_err(|_| Error::Poisoned)?;
        actor
            .as_mut()
            .ok_or(Error::Destroyed)?
            .prepare_personal()
            .map_err(|_| Error::Busy)
    }
    /// Lifecycle-only barrier. No registry lock is held while waiting for disk.
    pub fn flush_personal(&self) -> Result<(), Error> {
        let slots: Vec<_> = self
            .state
            .lock()
            .map_err(|_| Error::Poisoned)?
            .slots
            .values()
            .cloned()
            .collect();
        for slot in slots {
            let actor = slot.lock().map_err(|_| Error::Poisoned)?;
            if let Some(bridge) = actor.as_ref() {
                bridge.flush_personal().map_err(|_| Error::Busy)?;
            }
        }
        Ok(())
    }
    pub fn instance_count(&self) -> Result<usize, Error> {
        Ok(self.state.lock().map_err(|_| Error::Poisoned)?.slots.len())
    }
}
impl<E: HostExecutor + Send> Drop for ImeActorRegistry<E> {
    fn drop(&mut self) {
        let state = self
            .state
            .get_mut()
            .unwrap_or_else(|error| error.into_inner());
        for slot in state.slots.values() {
            let mut actor = slot.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(mut bridge) = actor.take() {
                bridge.shutdown();
            }
        }
    }
}

/// Grey-rollout native adapter, intentionally NOT connected to any OS editor or provider.
/// Cannot write/upload; callers must supply Uncertain until real native adapters are reviewed.
pub struct PreviewExecutor;
impl HostExecutor for PreviewExecutor {
    fn bind_scope(&mut self, _: Option<crate::ime_host_bridge::Scope>) {}
    fn inspect(
        &mut self,
    ) -> Result<crate::ime_host_bridge::HostState, crate::ime_host_bridge::Error> {
        Err(crate::ime_host_bridge::Error::Executor)
    }
    fn write_once(
        &mut self,
        _: crate::ime_host_bridge::HostState,
        _: crate::ime_transaction::HostWrite,
    ) -> crate::ime_host_bridge::HostOutcome {
        crate::ime_host_bridge::HostOutcome::Immediate(
            crate::ime_transaction::WriteResult::NotApplied,
        )
    }
    fn enqueue_asr(
        &mut self,
        _: Id,
        _: crate::ime_host_bridge::HostState,
        _: crate::ime_asr::AsrAttempt,
    ) {
    }
    fn recovery_ready(
        &mut self,
        _: crate::ime_host_bridge::WriteToken,
        _: crate::ime_transaction::RecoveryEvidence,
    ) -> bool {
        false
    }
    fn cancel_asr(&mut self, _: Id) {}
}

/// Shared wire facade used by both native export modules. IDs always remain decimal strings.
/// Responses wrap bridge JSON as an opaque string, preserving all u64/u128 integer precision.
pub struct NativeImeActors {
    registry: ImeActorRegistry<PreviewExecutor>,
}
impl NativeImeActors {
    pub fn new(capacity: usize) -> Result<Self, Error> {
        Ok(Self {
            registry: ImeActorRegistry::new(capacity)?,
        })
    }
    pub fn create(&self, config: &str) -> String {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Config {
            dataset: String,
            replica: String,
            #[serde(default)]
            asset_dir: Option<std::path::PathBuf>,
            #[serde(default)]
            native_asset_dir: Option<std::path::PathBuf>,
            #[serde(default)]
            personal_dir: Option<std::path::PathBuf>,
        }
        let result = (|| {
            if config.len() > 4096 {
                return Err(Error::InvalidConfig);
            }
            let c: Config = serde_json::from_str(config).map_err(|_| Error::InvalidConfig)?;
            let parse = |s: &str| -> Result<u128, Error> {
                let n: u128 = s.parse().map_err(|_| Error::InvalidConfig)?;
                if n == 0 || n.to_string() != s {
                    return Err(Error::InvalidConfig);
                }
                Ok(n)
            };
            self.registry.create_with_native_storage(
                parse(&c.dataset)?,
                parse(&c.replica)?,
                PreviewExecutor,
                c.asset_dir.as_deref(),
                c.personal_dir.as_deref(),
                c.native_asset_dir.as_deref(),
            )
        })();
        match result {
            Ok(handle) => serde_json::json!({"ok":true,"handle":handle}).to_string(),
            Err(e) => failure(e),
        }
    }
    pub fn dispatch(&self, handle: &str, frame: &str) -> String {
        match parse_handle(handle).and_then(|h| self.registry.dispatch_json(h, frame)) {
            Ok(response) => serde_json::json!({"ok":true,"response":response}).to_string(),
            Err(e) => failure(e),
        }
    }
    pub fn destroy(&self, handle: &str) -> String {
        match parse_handle(handle).and_then(|h| self.registry.destroy(h)) {
            Ok(()) => "{\"ok\":true}".into(),
            Err(e) => failure(e),
        }
    }
}
fn parse_handle(s: &str) -> Result<Id, Error> {
    if s.len() > 20 {
        return Err(Error::InvalidConfig);
    }
    let n: u64 = s.parse().map_err(|_| Error::InvalidConfig)?;
    if n == 0 || n.to_string() != s {
        return Err(Error::InvalidConfig);
    }
    Ok(Id(n))
}
fn failure(e: Error) -> String {
    let code = match e {
        Error::Destroyed => "destroyed",
        Error::Busy => "busy",
        Error::Limit => "limit",
        Error::Exhausted => "exhausted",
        Error::Poisoned => "poisoned",
        _ => "invalid_config",
    };
    serde_json::json!({"ok":false,"error":code}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn frame(request: u64, command: serde_json::Value) -> String {
        serde_json::json!({"version":1,"request":request.to_string(),"command":command}).to_string()
    }
    #[test]
    fn limits_identity_exhaustion_and_normal_statistics() {
        assert!(matches!(
            ImeActorRegistry::<PreviewExecutor>::new(0),
            Err(Error::InvalidCapacity)
        ));
        assert!(matches!(
            ImeActorRegistry::<PreviewExecutor>::new(65),
            Err(Error::InvalidCapacity)
        ));
        let r = ImeActorRegistry::new(1).unwrap();
        assert_eq!(r.create(0, 1, PreviewExecutor), Err(Error::InvalidConfig));
        let h = r.create(1, 1, PreviewExecutor).unwrap();
        let enter = frame(
            1,
            serde_json::json!({"command":"enter_editor","editor":"1","field":"normal","allow_learning":true,"target":"uncertain"}),
        );
        r.dispatch_json(h, &enter).unwrap();
        let stats: serde_json::Value = serde_json::from_str(
            &r.dispatch_json(
                h,
                &frame(2, serde_json::json!({"command":"rejection_stats"})),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(stats["events"][0]["pairs"], 0);
        r.destroy(h).unwrap();
        r.state.lock().unwrap().next = u64::MAX;
        assert_eq!(r.create(1, 1, PreviewExecutor), Err(Error::Exhausted));
    }
    #[test]
    fn lifecycle_capacity_destroyed_arc_and_nonreuse() {
        let r = ImeActorRegistry::new(1).unwrap();
        let h = r.create(1, 1, PreviewExecutor).unwrap();
        assert_eq!(r.create(1, 2, PreviewExecutor), Err(Error::Limit));
        let old = r.state.lock().unwrap().slots[&h.0].clone();
        r.destroy(h).unwrap();
        assert!(old.lock().unwrap().is_none());
        assert_eq!(r.dispatch_json(h, "{}"), Err(Error::Destroyed));
        assert_eq!(r.destroy(h), Err(Error::Destroyed));
        assert!(r.create(1, 2, PreviewExecutor).unwrap().0 > h.0);
    }
    #[test]
    fn concurrent_instances_are_isolated_and_actor_overlap_returns_busy() {
        let r = Arc::new(ImeActorRegistry::new(8).unwrap());
        let handles: Vec<_> = (1..=8)
            .map(|n| r.create(1, n, PreviewExecutor).unwrap())
            .collect();
        let threads: Vec<_> = handles.iter().copied().map(|h| {
            let r = Arc::clone(&r);
            std::thread::spawn(move || {
                let response = r.dispatch_json(h, &frame(1, serde_json::json!({"command":"enter_editor","editor":h,"field":"normal","allow_learning":true,"target":"uncertain"}))).unwrap();
                let value: serde_json::Value = serde_json::from_str(&response).unwrap();
                assert_eq!(value["events"][0]["scope"]["session"], h.0.to_string());
            })
        }).collect();
        for t in threads {
            t.join().unwrap();
        }
        let slot = r.state.lock().unwrap().slots[&handles[0].0].clone();
        let _guard = slot.lock().unwrap();
        assert_eq!(r.dispatch_json(handles[0], "{}"), Err(Error::Busy));
        assert!(r.dispatch_json(handles[1], "{}").is_ok());
    }
    #[test]
    fn destruction_signals_cleanup_and_poison_cannot_resurrect_an_actor() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct Cleanup(Arc<AtomicUsize>);
        impl HostExecutor for Cleanup {
            fn bind_scope(&mut self, scope: Option<crate::ime_host_bridge::Scope>) {
                if scope.is_none() {
                    self.0.fetch_add(1, Ordering::SeqCst);
                }
            }
            fn inspect(
                &mut self,
            ) -> Result<crate::ime_host_bridge::HostState, crate::ime_host_bridge::Error>
            {
                Err(crate::ime_host_bridge::Error::Executor)
            }
            fn write_once(
                &mut self,
                _: crate::ime_host_bridge::HostState,
                _: crate::ime_transaction::HostWrite,
            ) -> crate::ime_host_bridge::HostOutcome {
                panic!("never wired")
            }
            fn enqueue_asr(
                &mut self,
                _: Id,
                _: crate::ime_host_bridge::HostState,
                _: crate::ime_asr::AsrAttempt,
            ) {
                panic!("never wired")
            }
            fn recovery_ready(
                &mut self,
                _: crate::ime_host_bridge::WriteToken,
                _: crate::ime_transaction::RecoveryEvidence,
            ) -> bool {
                false
            }
            fn cancel_asr(&mut self, _: Id) {}
        }
        let count = Arc::new(AtomicUsize::new(0));
        let r = ImeActorRegistry::new(2).unwrap();
        let h = r.create(1, 1, Cleanup(count.clone())).unwrap();
        let slot = r.state.lock().unwrap().slots[&h.0].clone();
        let poison = slot.clone();
        assert!(std::thread::spawn(move || {
            let _guard = poison.lock().unwrap();
            panic!("injected panic");
        })
        .join()
        .is_err());
        assert_eq!(r.dispatch_json(h, "{}"), Err(Error::Poisoned));
        assert_eq!(r.destroy(h), Err(Error::Poisoned));
        assert_eq!(count.load(Ordering::SeqCst), 2); // create revocation + shutdown
        assert!(slot.lock().err().unwrap().into_inner().is_none());
        assert_eq!(r.dispatch_json(h, "{}"), Err(Error::Destroyed));
        let _ = r.create(1, 2, Cleanup(count.clone())).unwrap();
        drop(r);
        assert_eq!(count.load(Ordering::SeqCst), 4);
    }
    #[test]
    fn advanced_json_contract_survives_registry_and_stops_at_privacy_boundary() {
        let n = NativeImeActors::new(1).unwrap();
        let created: serde_json::Value =
            serde_json::from_str(&n.create(r#"{"dataset":"10","replica":"11"}"#)).unwrap();
        let h = created["handle"].as_str().unwrap();
        let commands = vec![
            serde_json::json!({"command":"enter_editor","editor":"1","field":"normal","allow_learning":true,"target":"uncertain"}),
            serde_json::json!({"command":"refresh_context","document_revision":"1","selection":{"start":0,"end":0},"composition":"nihao","before":"用 Docker","after":""}),
            serde_json::json!({"command":"spatial_decode","scope":{"session":h,"generation":"1","revision":"1"},"point":{"x":0.1,"y":0.5},"priors":[{"key":"a","probability":1.0}],"limit":6}),
            serde_json::json!({"command":"predict_next","scope":{"session":h,"generation":"1","revision":"1"},"dictionary":[{"left":"用 Docker","next":"部署","weight":10}],"limit":6}),
            serde_json::json!({"command":"segment_pinyin","scope":{"session":h,"generation":"1","revision":"1"},"dictionary":[{"pinyin":"nihao","text":"你好","weight":100}],"max_edits":1,"budget":100}),
            serde_json::json!({"command":"clear_touch_calibration"}),
        ];
        for (i, command) in commands.into_iter().enumerate() {
            let result = n.dispatch(h, &frame(i as u64 + 1, command));
            assert!(!result.contains("rejected"), "{result}");
        }
        let private = serde_json::json!({"command":"enter_editor","editor":"2","field":"password","allow_learning":true,"target":"uncertain"});
        n.dispatch(h, &frame(7, private));
        assert!(n
            .dispatch(
                h,
                &frame(8, serde_json::json!({"command":"touch_calibration_stats"}))
            )
            .contains("privacy_denied"));
        n.destroy(h);
        assert!(n.dispatch(h, "{}").contains("destroyed"));
    }
    #[test]
    fn native_wire_roundtrip_privacy_and_clear_stats() {
        let n = NativeImeActors::new(2).unwrap();
        let created: serde_json::Value =
            serde_json::from_str(&n.create(r#"{"dataset":"1","replica":"2"}"#)).unwrap();
        let h = created["handle"].as_str().unwrap();
        for (i, command) in [
            serde_json::json!({"command":"enter_editor","editor":"1","field":"password","allow_learning":true,"target":"uncertain"}),
            serde_json::json!({"command":"refresh_context","document_revision":"1","selection":{"start":0,"end":0},"composition":"secret","before":"","after":""}),
            serde_json::json!({"command":"rejection_stats"}),
            serde_json::json!({"command":"capture_rejection","revision":"1","chosen":"0"}),
        ].into_iter().enumerate() {
            let response: serde_json::Value = serde_json::from_str(&n.dispatch(h, &frame(i as u64+1, command))).unwrap();
            assert_eq!(response["ok"], true);
            if i >= 2 { assert!(response["response"].as_str().unwrap().contains("privacy_denied")); }
        }
        assert!(n
            .dispatch(
                h,
                &frame(5, serde_json::json!({"command":"clear_rejections"}))
            )
            .contains("rejections_cleared"));
        assert_eq!(n.destroy(h), "{\"ok\":true}");
        assert!(n.dispatch(h, "{}").contains("destroyed"));
        assert!(n
            .create(r#"{"dataset":1,"replica":"2"}"#)
            .contains("invalid_config"));
    }
}
