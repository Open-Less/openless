//! Serial optional I/O prefetch after core + first local candidates. Does not enable a model,
//! deploy Rime, or delay core readiness. Registry epoch invalidation discards late publications.
//! Byte accounting is logical owned/mapped/native/cache storage, NOT resident RSS/PSS.
use super::*;
#[derive(Default, Debug, Serialize, PartialEq, Eq)]
pub struct WorkingSet {
    pub owned_bytes: usize,
    pub mapped_bytes: usize,
    pub native_file_bytes: usize,
    pub cache_bytes: usize,
    pub pending_loads: usize,
}
impl WorkingSet {
    pub fn accounted_bytes(&self) -> usize {
        self.owned_bytes
            .saturating_add(self.mapped_bytes)
            .saturating_add(self.native_file_bytes)
            .saturating_add(self.cache_bytes)
    }
}
impl ResourceRegistry {
    pub fn working_set(&self) -> WorkingSet {
        let s = self.state.lock();
        let mut out = WorkingSet::default();
        for flight in s.entries.values() {
            match &*flight.state.lock() {
                FlightState::Loading => out.pending_loads += 1,
                FlightState::Ready { weak, .. } => {
                    if let Some(owner) = weak.upgrade() {
                        match &owner.mapping {
                            ResourceStorage::Owned(b) => out.owned_bytes += b.len(),
                            ResourceStorage::Mapped(m) => out.mapped_bytes += m.len(),
                            ResourceStorage::Native(n) => out.native_file_bytes += n.bytes,
                        }
                    }
                }
                FlightState::Failed(_) => (),
            }
        }
        out.cache_bytes = self.caches.lock().values().map(BoundedCache::bytes).sum();
        out
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub core_ready: bool,
    pub first_local_snapshot: bool,
    pub idle_ms: u64,
    pub capture_starting: bool,
    pub budget_bytes: usize,
    /// Immutable installed files only. Host passes the same trusted asset directory as actors.
    pub auxiliary: Vec<std::path::PathBuf>,
    pub rank32: Option<std::path::PathBuf>,
}
#[derive(Default, Serialize)]
struct State {
    running: bool,
    stage: &'static str,
    completed: usize,
    error: Option<String>,
    reserved_bytes: usize,
}
fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(State::default()))
}
// Input Vec + boxed artifact + model validation workspace. Conservative transient reservation,
// not a claim about the OS page cache or unrelated actor allocations.
const RESERVATION: usize = 24 * 1024 * 1024;
static COMPLETED: Condvar = Condvar::new();
pub fn start(request: Request) -> Result<(), &'static str> {
    start_in(shared_registry(), request)
}
fn start_in(registry: &'static ResourceRegistry, request: Request) -> Result<(), &'static str> {
    if !request.core_ready
        || request.auxiliary.len() > 4
        || request.budget_bytes > 1024 * 1024 * 1024
    {
        return Err("warmup admission");
    }
    let mut s = state().lock();
    if s.running {
        return Err("warmup busy");
    }
    let admitted = registry
        .working_set()
        .accounted_bytes()
        .checked_add(RESERVATION)
        .is_some_and(|n| n <= request.budget_bytes);
    let ticket = registry
        .optional_ticket(
            request.first_local_snapshot,
            request.idle_ms,
            request.capture_starting,
            admitted,
        )
        .ok_or("warmup deferred")?;
    *s = State {
        running: true,
        stage: "auxiliary",
        reserved_bytes: RESERVATION,
        ..State::default()
    };
    std::thread::Builder::new()
        .name("ime-staged-warmup".into())
        .spawn(move || {
            let result =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<(), String> {
                    for (model, path) in request
                        .auxiliary
                        .into_iter()
                        .map(|p| (false, p))
                        .chain(request.rank32.into_iter().map(|p| (true, p)))
                    {
                        state().lock().stage = if model { "rank32" } else { "auxiliary" };
                        // Recheck both pressure epoch and budget before each stage. Neither busy capture
                        // nor a key event should be followed by a newly started optional read.
                        if registry.optional_ticket(true, request.idle_ms, false, true)
                            != Some(ticket)
                        {
                            return Err("stale optional load".into());
                        }
                        if registry
                            .working_set()
                            .accounted_bytes()
                            .saturating_add(RESERVATION)
                            > request.budget_bytes
                        {
                            return Err("working set budget".into());
                        }
                        installed_asset_in(registry, &path, Some(ticket), model)?;
                        state().lock().completed += 1;
                    }
                    Ok(())
                }))
                .unwrap_or_else(|_| Err("warmup panic".into()));
            let mut s = state().lock();
            s.running = false;
            s.reserved_bytes = 0;
            s.stage = if result.is_ok() { "ready" } else { "deferred" };
            s.error = result.err();
            COMPLETED.notify_all();
        })
        .map_err(|_| {
            s.running = false;
            s.reserved_bytes = 0;
            s.stage = "deferred";
            "warmup worker"
        })?;
    Ok(())
}
pub fn status() -> serde_json::Value {
    let s = state().lock();
    serde_json::json!({"ok":true,"warmup":&*s,"working_set":shared_registry().working_set(),"resident_bytes":null})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_owned_accounting_and_trim_with_live_lease() {
        let r = ResourceRegistry::default();
        let key = ResourceKey {
            kind: "test".into(),
            locale: "zh".into(),
            content_hash: "1".into(),
            format_version: 1,
        };
        let owner = r
            .load(key.clone(), None, || {
                Ok(ResourceOwner {
                    key,
                    mapping: ResourceStorage::Owned(vec![0; 123].into_boxed_slice()),
                })
            })
            .unwrap();
        assert_eq!(r.working_set().owned_bytes, 123);
        r.trim(MemorySignal::Critical);
        assert_eq!(r.working_set().owned_bytes, 123);
        drop(owner);
        assert_eq!(r.working_set().owned_bytes, 0);
    }
    #[test]
    fn admission_core_idle_capture_and_budget() {
        let r = ResourceRegistry::default();
        assert!(r.optional_ticket(false, 200, false, true).is_none());
        assert!(r.optional_ticket(true, 199, false, true).is_none());
        assert!(r.optional_ticket(true, 200, true, true).is_none());
        assert!(r.optional_ticket(true, 200, false, false).is_none());
        let ticket = r.optional_ticket(true, 200, false, true).unwrap();
        r.invalidate_optional();
        assert_ne!(r.optional_ticket(true, 200, false, true), Some(ticket));
        let request = Request {
            core_ready: true,
            first_local_snapshot: true,
            idle_ms: 200,
            capture_starting: false,
            budget_bytes: 0,
            auxiliary: vec![],
            rank32: None,
        };
        assert_eq!(start(request), Err("warmup deferred"));

        // Exercise real serial dictionary -> validated model prefetch, not a mock job.
        let dir = std::env::temp_dir().join(format!("ime-warmup-{}", uuid::Uuid::new_v4()));
        crate::fs_ops::create_dir_all(&dir).unwrap();
        let dict = dir.join("aux.tsv");
        let model = dir.join("rank.olrt");
        crate::fs_ops::write(&dict, "nihao\t你好\t1\n").unwrap();
        crate::fs_ops::write(
            &model,
            include_bytes!("../ime_reranker/fixtures/boundary.olrt"),
        )
        .unwrap();
        let ticket = r.optional_ticket(true, 200, false, true).unwrap();
        let dictionary = installed_asset_in(&r, &dict, Some(ticket), false).unwrap();
        let hit = installed_asset_in(&r, &dict, Some(ticket), false).unwrap();
        assert!(std::sync::Arc::ptr_eq(&dictionary, &hit));
        #[cfg(unix)]
        assert_eq!(r.manifest.lock().len(), 1);
        drop(hit);
        let weights = installed_asset_in(&r, &model, Some(ticket), true).unwrap();
        assert_eq!(
            r.working_set().owned_bytes,
            dictionary.len() + weights.len()
        );
        r.invalidate_optional();
        assert!(installed_asset_in(&r, &dict, Some(ticket), false).is_err());
        crate::fs_ops::write(&model, b"bad model").unwrap();
        assert!(installed_asset_in(&r, &model, None, true).is_err());
        crate::fs_ops::write(
            &model,
            include_bytes!("../ime_reranker/fixtures/boundary.olrt"),
        )
        .unwrap();
        let request = Request {
            core_ready: true,
            first_local_snapshot: true,
            idle_ms: 200,
            capture_starting: false,
            budget_bytes: 1024 * 1024 * 1024,
            auxiliary: vec![dict],
            rank32: Some(model),
        };
        start_in(Box::leak(Box::new(ResourceRegistry::default())), request).unwrap();
        let mut s = state().lock();
        while s.running {
            assert!(!COMPLETED
                .wait_for(&mut s, std::time::Duration::from_secs(10))
                .timed_out());
        }
        assert_eq!(s.completed, 2);
        assert_eq!(s.stage, "ready");
        assert!(s.error.is_none());
        assert_eq!(s.reserved_bytes, 0);
        drop(s);
        crate::fs_ops::remove_dir_all(dir).unwrap();
    }
}
