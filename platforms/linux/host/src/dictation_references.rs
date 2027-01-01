use openless_core::{dictation_references::*, SessionId};
use std::{
    collections::{hash_map::Entry, HashMap},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, Weak,
    },
    time::Instant,
};

struct Session {
    registry: Registry,
    id: SessionId,
    backend: Weak<openless_core::OpenLessBackend>,
    collecting: AtomicBool,
    data: Mutex<Data>,
    feedback: Mutex<(u32, Option<String>)>,
    notice_clock: Mutex<NoticeTimer>,
}
struct Data {
    started: Instant,
    filter: ClipboardFilter,
    collector: Collector,
    notice: Option<String>,
}

// Core owns the registration. The recorder and clipboard poller may end earlier.
#[derive(Clone, Debug, Default)]
pub struct Registry {
    sessions: Arc<Mutex<HashMap<SessionId, Weak<Session>>>>,
}

struct Registration(Arc<Session>);

impl Registry {
    fn register(
        &self,
        id: SessionId,
        backend: Weak<openless_core::OpenLessBackend>,
        revision: u64,
    ) -> Option<Registration> {
        let session = Arc::new(Session {
            registry: self.clone(),
            id,
            backend,
            collecting: AtomicBool::new(true),
            feedback: Mutex::new((0, None)),
            notice_clock: Mutex::new(NoticeTimer::default()),
            data: Mutex::new(Data {
                started: Instant::now(),
                filter: ClipboardFilter::new(revision),
                collector: Collector::default(),
                notice: None,
            }),
        });
        let mut sessions = self.sessions.lock().unwrap();
        let Entry::Vacant(slot) = sessions.entry(id) else { return None };
        slot.insert(Arc::downgrade(&session));
        Some(Registration(session))
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        self.0.collecting.store(false, Ordering::Release);
        let mut sessions = self.0.registry.sessions.lock().unwrap();
        if sessions.get(&self.0.id).is_some_and(|slot| std::ptr::eq(slot.as_ptr(), self.0.as_ref())) {
            sessions.remove(&self.0.id);
        }
    }
}

fn authorized(session: &Session) -> bool {
    session.backend.upgrade().is_some_and(|backend| backend.dictation_references_enabled())
        && session.registry.lookup(session.id).is_some_and(|current| std::ptr::eq(current.as_ref(), session))
}
fn speech_anchor(session: &Session) -> Option<usize> {
    session.backend.upgrade()?.dictation_reference_anchor(session.id)
}
fn collect(session: &Session, snapshot: crate::clipboard::Snapshot, stopped: bool, anchor: Option<usize>) {
    let Some(backend) = session.backend.upgrade() else { return };
    let Some(store) = backend.reference_store() else { return };
    let mut data = session.data.lock().unwrap();
    let previous = data.collector.references.len();
    if !authorized(session) { session.collecting.store(false, Ordering::Release); return; }
    if !stopped && !session.collecting.load(Ordering::Acquire) { return; }
    let (hash, size) = snapshot.content.as_ref().map(ClipboardContent::fingerprint).unwrap_or((0, 0));
    match data.filter.observe(snapshot.revision, hash, size, snapshot.own) {
        FilterResult::Accept => {
            if let Some(content) = snapshot.content {
                let elapsed = data.started.elapsed().as_millis() as u64;
                data.notice = data.collector.capture(store, elapsed, content, anchor);
            }
        }
        FilterResult::TooLarge => data.notice = Some("tooLarge".into()),
        _ => {}
    }
    *session.feedback.lock().unwrap() = (data.collector.references.len() as u32, data.notice.clone());
    let changed = previous != data.collector.references.len();
    drop(data);
    if changed { backend.refresh_dictation_references(session.id); }
}
pub(crate) struct Lease {
    session: Weak<Session>,
    clipboard: crate::LinuxClipboard,
}
impl Lease {
    pub(crate) fn start(
        clipboard: crate::LinuxClipboard,
        id: SessionId,
        enabled: bool,
        backend: &crate::backend::LinuxBackendSlot,
        registry: &Registry,
    ) -> Option<Self> {
        if !enabled { return None; }
        let backend = backend.lock().expect("Linux backend slot").upgrade()?;
        if !backend.dictation_references_enabled() { return None; }
        let baseline = clipboard.snapshot()?;
        backend.reference_store()?;
        let registration = registry.register(id, Arc::downgrade(&backend), baseline.revision)?;
        let session = Arc::downgrade(&registration.0);
        if !backend.retain_dictation_references(id, registration) { return None; }
        let polling = session.clone();
        let capture = clipboard.clone();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(std::time::Duration::from_millis(100));
                let Some(worker) = polling.upgrade() else { break };
                if !worker.collecting.load(Ordering::Acquire) { break; }
                if !authorized(&worker) { worker.collecting.store(false, Ordering::Release); break; }
                let anchor = speech_anchor(&worker);
                drop(worker);
                let snapshot = capture.snapshot();
                let Some(worker) = polling.upgrade() else { break };
                if snapshot.is_none() && !capture.supported() {
                    let mut data = worker.data.lock().unwrap(); data.notice = Some("captureFailed".into());
                    *worker.feedback.lock().unwrap() = (data.collector.references.len() as u32, data.notice.clone());
                    worker.collecting.store(false, Ordering::Release); break;
                }
                if !worker.collecting.load(Ordering::Acquire) { break; }
                if let Some(snapshot) = snapshot { collect(&worker, snapshot, false, anchor); }
            }
        });
        Some(Self { session, clipboard })
    }
    pub(crate) fn stop(self) {
        let Some(session) = self.session.upgrade() else { return };
        session.collecting.store(false, Ordering::Release);
        if !authorized(&session) { return; }
        let anchor = speech_anchor(&session);
        drop(session);
        let final_snapshot = self.clipboard.snapshot();
        if let (Some(session), Some(snapshot)) = (self.session.upgrade(), final_snapshot) {
            collect(&session, snapshot, true, anchor);
        }
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(session) = self.session.upgrade() {
            session.collecting.store(false, Ordering::Release);
        }
    }
}
#[derive(Default)]
pub struct Feedback { pub count: u32, pub notice: Option<String>, pub notice_id: Option<String>, pub expires_at_ms: Option<u64> }

impl Registry {
    fn lookup(&self, id: SessionId) -> Option<Arc<Session>> {
        self.sessions.lock().unwrap().get(&id)?.upgrade()
    }

    pub(crate) fn enrich(&self, id: SessionId, text: String, duration_ms: u64) -> String {
        openless_core::dictation_references::enrich(&text, &self.references(id), duration_ms)
    }
    pub(crate) fn references(&self, id: SessionId) -> Vec<Reference> {
        let Some(session) = self.lookup(id) else { return Vec::new(); };
        let data = session.data.lock().unwrap();
        data.collector.references.clone()
    }
    pub(crate) fn discard_unpublished(&self, id: SessionId) -> futures_util::future::BoxFuture<'static, ()> {
        // Revoke even a final snapshot before waiting for an in-flight capture.
        let current = self.sessions.lock().unwrap().remove(&id);
        let Some(session) = current.and_then(|slot| slot.upgrade()) else { return Box::pin(async {}) };
        session.collecting.store(false, Ordering::Release);
        let cleanup = tokio::task::spawn_blocking(move || {
            let collector = std::mem::take(&mut session.data.lock().unwrap().collector);
            collector.discard_unpublished();
        });
        Box::pin(async move {
            if let Err(error) = cleanup.await {
                log::warn!("[references] cancelled copy cleanup failed: {error}");
            }
        })
    }
    pub(crate) fn delivery_plan(&self, id: SessionId, text: &str) -> Vec<DeliveryPart> {
        let Some(session) = self.lookup(id) else { return vec![DeliveryPart::Text(text.into())]; };
        let data = session.data.lock().unwrap();
        openless_core::dictation_references::delivery_plan(text, &data.collector.references)
    }
    pub fn feedback(&self, id: SessionId) -> Feedback {
        let Some(session) = self.lookup(id) else { return Feedback::default(); };
        let feedback = session.feedback.lock().unwrap();
        let mut clock = session.notice_clock.lock().unwrap();
        let notice = clock.project(feedback.1.as_deref());
        Feedback { count: feedback.0, notice_id: notice.as_ref().and_then(|_| clock.id().map(str::to_owned)), expires_at_ms: notice.as_ref().and_then(|_| clock.expires_at_ms()), notice }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn references_survive_recording_stop_and_release_per_session() {
        crate::install_host_ports().unwrap();
        let root = std::env::temp_dir().join(format!("openless-refs-{}", uuid::Uuid::new_v4()));
        let data = root.join("data");
        let cache = root.join("cache");
        let store = ReferenceStore::open(&data, &cache).unwrap();
        let registry = Registry::default();
        let first = SessionId::new();
        let delivered = registry.register(first, Weak::new(), 0).unwrap();
        let weak = Arc::downgrade(&delivered.0);
        let image = ClipboardContent::Image(b"sample".to_vec(), "png");
        delivered.0.data.lock().unwrap().collector.capture(&store, 1, image, None);
        delivered.0.collecting.store(false, Ordering::Release);

        let second = SessionId::new();
        let cancelled = registry.register(second, Weak::new(), 0).unwrap();
        let (cleanup, unpublished) = {
            let mut capture = cancelled.0.data.lock().unwrap();
            let cleanup = registry.discard_unpublished(second);
            assert!(registry.lookup(second).is_none());
            // An already admitted copy can finish after cancellation revoked new reads.
            capture.collector.capture(&store, 1, ClipboardContent::Text("fixture".into()), None);
            (cleanup, capture.collector.references[0].path.clone())
        };
        drop(cancelled);
        cleanup.await;
        assert!(!unpublished.exists());

        let image = registry.references(first).remove(0);
        let plan = registry.delivery_plan(first, &render(&image));
        assert!(matches!(plan.as_slice(), [DeliveryPart::Image { path, .. }] if *path == image.path));
        drop(delivered);
        assert!(registry.references(first).is_empty());
        assert!(weak.upgrade().is_none());
        assert!(image.path.exists());
        drop(store);
        let restarted = ReferenceStore::open(&data, &cache).unwrap();
        assert!(!image.path.exists());
        drop(restarted);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn references_are_isolated_even_when_backends_share_a_session_id() {
        let id = SessionId::new();
        let left = Registry::default();
        let right = Registry::default();
        let active = left.register(id, Weak::new(), 0).unwrap();
        *active.0.feedback.lock().unwrap() = (1, None);
        assert_eq!(right.feedback(id).count, 0);
        let cancelled = right.register(id, Weak::new(), 0).unwrap();
        assert!(right.register(id, Weak::new(), 0).is_none());
        let reader = right.lookup(id).unwrap();
        let pending = Arc::downgrade(&reader);
        right.discard_unpublished(id).await;
        right.discard_unpublished(id).await;
        assert!(right.lookup(id).is_none());
        let successor = right.register(id, Weak::new(), 0).unwrap();
        drop(cancelled);
        assert!(pending.upgrade().is_some());
        drop(reader);
        assert!(pending.upgrade().is_none());
        assert!(Arc::ptr_eq(&right.lookup(id).unwrap(), &successor.0));
        assert_eq!(left.feedback(id).count, 1);
        drop((active, successor));
        assert!(left.lookup(id).is_none() && right.lookup(id).is_none());
    }
}
