use openless_core::{dictation_references::*, SessionId};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::Instant,
};
static STORE: OnceLock<Option<ReferenceStore>> = OnceLock::new();
fn backend_slot() -> &'static Mutex<std::sync::Weak<openless_core::OpenLessBackend>> {
    static BACKEND: OnceLock<Mutex<std::sync::Weak<openless_core::OpenLessBackend>>> =
        OnceLock::new();
    BACKEND.get_or_init(Default::default)
}
pub(crate) fn bind_backend(backend: &Arc<openless_core::OpenLessBackend>) {
    *backend_slot().lock().unwrap() = Arc::downgrade(backend);
}
pub fn initialize(data: &Path) {
    let root = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(|home| PathBuf::from(home).join("openless").join("copy"))
        .unwrap_or_else(|| data.join("copy"));
    STORE.get_or_init(|| {
        ReferenceStore::for_process(root)
            .map_err(|e| log::warn!("[references] startup: {e}"))
            .ok()
    });
}
struct Session {
    backend: std::sync::Weak<openless_core::OpenLessBackend>,
    collecting: AtomicBool,
    data: Mutex<Data>,
    feedback: Mutex<(u32, Option<String>)>,
    notice_clock: Mutex<NoticeTimer>,
}
fn authorized(session: &Session) -> bool {
    session
        .backend
        .upgrade()
        .is_some_and(|backend| backend.dictation_references_enabled())
}
struct Data {
    dir: PathBuf,
    started: Instant,
    filter: Option<ClipboardFilter>,
    collector: Collector,
    notice: Option<String>,
}
impl Data {
    fn observe(&mut self, snapshot: crate::clipboard::Snapshot, anchor: Option<usize>) {
        let (hash, size) = snapshot
            .content
            .as_ref()
            .map(ClipboardContent::fingerprint)
            .unwrap_or((0, 0));
        if self.filter.is_none() {
            // If the initial snapshot timed out, the first successful poll becomes
            // the baseline. Later clipboard revisions remain collectible.
            self.filter = Some(ClipboardFilter::new(snapshot.revision));
            return;
        }
        let filter = self.filter.as_mut().expect("filter initialized above");
        match filter.observe(snapshot.revision, hash, size, snapshot.own) {
            FilterResult::Accept => {
                if let Some(content) = snapshot.content {
                    let elapsed = self.started.elapsed().as_millis() as u64;
                    let dir = self.dir.clone();
                    self.notice = self.collector.capture_at(&dir, elapsed, content, anchor);
                }
            }
            FilterResult::TooLarge => self.notice = Some("tooLarge".into()),
            _ => {}
        }
    }
}
fn sessions() -> &'static Mutex<HashMap<SessionId, Arc<Session>>> {
    static SESSIONS: OnceLock<Mutex<HashMap<SessionId, Arc<Session>>>> = OnceLock::new();
    SESSIONS.get_or_init(Default::default)
}
fn speech_anchor(session: &Session) -> Option<usize> {
    let id = sessions()
        .lock()
        .unwrap()
        .iter()
        .find_map(|(id, current)| std::ptr::eq(current.as_ref(), session).then_some(*id))?;
    session.backend.upgrade()?.dictation_reference_anchor(id)
}
fn collect(
    session: &Session,
    snapshot: crate::clipboard::Snapshot,
    stopped: bool,
    anchor: Option<usize>,
) {
    let id = sessions()
        .lock()
        .unwrap()
        .iter()
        .find_map(|(id, current)| std::ptr::eq(current.as_ref(), session).then_some(*id));
    let backend = session.backend.upgrade();
    let mut data = session.data.lock().unwrap();
    let previous = data.collector.references.len();
    if !authorized(session) {
        session.collecting.store(false, Ordering::Release);
        return;
    }
    if !stopped && !session.collecting.load(Ordering::Acquire) {
        return;
    }
    data.observe(snapshot, anchor);
    *session.feedback.lock().unwrap() =
        (data.collector.references.len() as u32, data.notice.clone());
    let changed = previous != data.collector.references.len();
    drop(data);
    if let (true, Some(backend), Some(id)) = (changed, backend, id) {
        backend.refresh_dictation_references(id);
    }
}
pub(crate) struct Lease {
    id: SessionId,
    session: Arc<Session>,
    stopped: bool,
}
/// Acquire the pre-recording clipboard revision used as the privacy baseline.
///
/// A single timed-out read leaves the filter unseeded, and the polling
/// worker then promotes its first successful snapshot to the baseline —
/// silently swallowing any copy made between recording start and that
/// first poll. Retry a bounded number of times so a transiently slow
/// clipboard worker does not open that window. When every attempt fails,
/// `None` keeps the existing privacy-safe fallback (first poll becomes
/// the baseline and is never collected).
fn acquire_baseline(
    mut snapshot: impl FnMut() -> Option<crate::clipboard::Snapshot>,
    attempts: usize,
) -> Option<u64> {
    for _ in 0..attempts.max(1) {
        if let Some(snapshot) = snapshot() {
            return Some(snapshot.revision);
        }
    }
    None
}
impl Lease {
    pub(crate) fn start(id: SessionId, enabled: bool) -> Option<Self> {
        if !enabled {
            return None;
        }
        let backend = backend_slot().lock().unwrap().upgrade()?;
        if !backend.dictation_references_enabled() {
            return None;
        }
        let baseline = acquire_baseline(crate::clipboard::snapshot, 3);
        let dir = STORE.get()?.as_ref()?.begin(&id.to_string(), 0).ok()?;
        let session = Arc::new(Session {
            backend: Arc::downgrade(&backend),
            collecting: AtomicBool::new(true),
            feedback: Mutex::new((0, None)),
            notice_clock: Mutex::new(NoticeTimer::default()),
            data: Mutex::new(Data {
                dir,
                started: Instant::now(),
                filter: baseline.map(ClipboardFilter::new),
                collector: Collector::default(),
                notice: None,
            }),
        });
        sessions().lock().unwrap().insert(id, session.clone());
        let worker = session.clone();
        std::thread::spawn(move || {
            while worker.collecting.load(Ordering::Acquire) {
                std::thread::sleep(std::time::Duration::from_millis(100));
                if !authorized(&worker) {
                    worker.collecting.store(false, Ordering::Release);
                    break;
                }
                let anchor = speech_anchor(&worker);
                let snapshot = crate::clipboard::snapshot();
                if snapshot.is_none() && !crate::clipboard::supported() {
                    // A dead clipboard worker is transient: `snapshot()`
                    // itself drives service recovery on the next attempt.
                    // Keep polling (the loop sleeps between attempts) so
                    // copies are still captured after the worker returns,
                    // instead of abandoning material capture for the rest
                    // of the recording. The first successful snapshot after
                    // recovery still becomes the uncollected baseline.
                    let mut data = worker.data.lock().unwrap();
                    data.notice = Some("captureFailed".into());
                    *worker.feedback.lock().unwrap() =
                        (data.collector.references.len() as u32, data.notice.clone());
                    continue;
                }
                if !worker.collecting.load(Ordering::Acquire) {
                    break;
                }
                if let Some(snapshot) = snapshot {
                    collect(&worker, snapshot, false, anchor);
                }
            }
        });
        Some(Self {
            id,
            session,
            stopped: false,
        })
    }
    pub(crate) fn stop(mut self) {
        self.stopped = true;
        self.session.collecting.store(false, Ordering::Release);
        if !authorized(&self.session) {
            return;
        }
        let anchor = speech_anchor(&self.session);
        let final_snapshot = crate::clipboard::snapshot();
        if let Some(snapshot) = final_snapshot {
            collect(&self.session, snapshot, true, anchor);
        }
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.session.collecting.store(false, Ordering::Release);
        if !self.stopped {
            retire(self.id);
        }
    }
}
pub(crate) fn enrich(id: SessionId, text: String, duration_ms: u64) -> String {
    openless_core::dictation_references::enrich(&text, &references(id), duration_ms)
}
pub(crate) fn references(id: SessionId) -> Vec<Reference> {
    let session = sessions().lock().unwrap().get(&id).cloned();
    let Some(session) = session else {
        return Vec::new();
    };
    let data = session.data.lock().unwrap();
    data.collector.references.clone()
}
fn owners() -> &'static Mutex<HashMap<SessionId, usize>> {
    static OWNERS: OnceLock<Mutex<HashMap<SessionId, usize>>> = OnceLock::new();
    OWNERS.get_or_init(Default::default)
}

/// Keeps references available while insertion routes are still using them.
pub(crate) struct Retention(SessionId);
impl Retention {
    pub(crate) fn new(id: SessionId) -> Self {
        *owners().lock().unwrap().entry(id).or_default() += 1;
        Self(id)
    }
}
impl Drop for Retention {
    fn drop(&mut self) {
        let mut owners = owners().lock().unwrap();
        let count = owners.get_mut(&self.0).expect("retention registered");
        *count -= 1;
        if *count == 0 {
            owners.remove(&self.0);
            remove_session(self.0);
        }
    }
}
pub(crate) fn retire(id: SessionId) {
    let owners = owners().lock().unwrap();
    if !owners.contains_key(&id) {
        remove_session(id);
    }
}
fn remove_session(id: SessionId) {
    if let Some(s) = sessions().lock().unwrap().remove(&id) {
        s.collecting.store(false, Ordering::Release);
    }
}
pub(crate) fn delivery_plan(id: SessionId, text: &str) -> Vec<DeliveryPart> {
    let session = sessions().lock().unwrap().get(&id).cloned();
    let Some(session) = session else {
        return vec![DeliveryPart::Text(text.into())];
    };
    let data = session.data.lock().unwrap();
    openless_core::dictation_references::delivery_plan(text, &data.collector.references)
}
pub fn supported() -> Option<bool> {
    crate::clipboard::passive_status()
}
#[derive(Default)]
pub struct Feedback {
    pub count: u32,
    pub notice: Option<String>,
    pub notice_id: Option<String>,
    pub expires_at_ms: Option<u64>,
}
pub fn feedback(id: SessionId) -> Feedback {
    let session = sessions().lock().unwrap().get(&id).cloned();
    let Some(session) = session else {
        return Feedback::default();
    };
    let feedback = session.feedback.lock().unwrap();
    let mut clock = session.notice_clock.lock().unwrap();
    let notice = clock.project(feedback.1.as_deref());
    Feedback {
        count: feedback.0,
        notice_id: notice.as_ref().and_then(|_| clock.id().map(str::to_owned)),
        expires_at_ms: notice.as_ref().and_then(|_| clock.expires_at_ms()),
        notice,
    }
}

#[cfg(test)]
pub(crate) fn seed_session(id: SessionId, dir: PathBuf) -> Lease {
    let session = Arc::new(Session {
        backend: Default::default(),
        collecting: AtomicBool::new(true),
        data: Mutex::new(Data {
            dir,
            started: Instant::now(),
            filter: None,
            collector: Collector::default(),
            notice: None,
        }),
        feedback: Default::default(),
        notice_clock: Default::default(),
    });
    sessions().lock().unwrap().insert(id, session.clone());
    Lease {
        id,
        session,
        stopped: false,
    }
}
#[cfg(test)]
pub(crate) fn contains_session(id: SessionId) -> bool {
    sessions().lock().unwrap().contains_key(&id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_start_uses_first_poll_as_baseline_then_captures_material() {
        let dir = tempfile::tempdir().unwrap();
        let id = SessionId::new();
        let lease = seed_session(id, dir.path().to_owned());
        let snapshot = |revision, text: &str| crate::clipboard::Snapshot {
            revision,
            own: false,
            content: Some(ClipboardContent::Text(text.into())),
        };
        let mut data = lease.session.data.lock().unwrap();
        data.observe(snapshot(10, "private preexisting clipboard"), None);
        assert!(data.collector.references.is_empty());
        data.observe(snapshot(10, "private preexisting clipboard"), None);
        assert!(data.collector.references.is_empty());
        data.observe(snapshot(11, "new reference"), Some(3));
        assert_eq!(data.collector.references.len(), 1);
        let files = std::fs::read_dir(dir.path())
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(
            std::fs::read_to_string(files[0].path()).unwrap(),
            "new reference"
        );
        drop(data);
        drop(lease);
        assert!(!contains_session(id));
    }

    #[test]
    fn dropped_recording_retires_but_stopped_recording_preserves_for_delivery() {
        let dir = tempfile::tempdir().unwrap();
        let id = SessionId::new();
        drop(seed_session(id, dir.path().into()));
        assert!(!contains_session(id));
        let lease = seed_session(id, dir.path().into());
        lease.stop();
        assert!(contains_session(id));
        retire(id);
        assert!(!contains_session(id));
    }

    #[test]
    fn baseline_retries_past_transient_timeouts_then_captures_new_copies() {
        use std::cell::Cell;
        let attempts = Cell::new(0);
        let baseline = acquire_baseline(
            || {
                let attempt = attempts.get() + 1;
                attempts.set(attempt);
                (attempt >= 3).then_some(crate::clipboard::Snapshot {
                    revision: 10,
                    own: false,
                    content: Some(ClipboardContent::Text("preexisting".into())),
                })
            },
            3,
        );
        assert_eq!(baseline, Some(10));
        assert_eq!(attempts.get(), 3);
        // Persistent failure keeps the privacy-safe unseeded fallback:
        // the first post-start poll becomes the baseline, never collected.
        let never = acquire_baseline(|| None, 3);
        assert_eq!(never, None);
    }

    #[test]
    fn child_retirement_waits_for_all_route_owners() {
        let dir = tempfile::tempdir().unwrap();
        let id = SessionId::new();
        let lease = seed_session(id, dir.path().into());
        let first = Retention::new(id);
        let second = Retention::new(id);
        retire(id);
        drop(lease);
        drop(first);
        assert!(contains_session(id));
        drop(second);
        assert!(!contains_session(id));
    }
}
