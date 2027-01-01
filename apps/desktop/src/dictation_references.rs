use openless_core::{dictation_references::*, SessionId};
use parking_lot::Mutex;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
mod windows_formats;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Weak,
    },
    time::Instant,
};

#[derive(Clone, Default)]
pub(crate) struct ClipboardWrites(Arc<Mutex<usize>>);

pub(crate) struct SelfWrite(Arc<Mutex<usize>>);

impl ClipboardWrites {
    pub(crate) fn begin(&self) -> SelfWrite {
        *self.0.lock() += 1;
        SelfWrite(Arc::clone(&self.0))
    }
}
impl Drop for SelfWrite {
    fn drop(&mut self) {
        *self.0.lock() -= 1;
    }
}
struct Session {
    id: SessionId,
    host: Weak<References>,
    writes: ClipboardWrites,
    backend: Weak<openless_core::OpenLessBackend>,
    notice_clock: Mutex<NoticeTimer>,
    collecting: AtomicBool,
    feedback: Mutex<(u32, Option<String>)>,
    data: Mutex<Collection>,
}
impl Session {
    fn current(&self) -> bool {
        self.host
            .upgrade()
            .and_then(|host| host.session(self.id))
            .is_some_and(|current| std::ptr::eq(current.as_ref(), self))
    }
}
fn authorized(session: &Session) -> bool {
    session
        .backend
        .upgrade()
        .is_some_and(|backend| backend.dictation_references_enabled())
        && session.current()
}
struct Collection {
    store: ReferenceStore,
    started: Instant,
    collector: Collector,
    filter: ClipboardFilter,
    notice: Option<String>,
}

#[derive(Default)]
pub(crate) struct References {
    slots: Mutex<HashMap<SessionId, Slot>>,
    pub(crate) writes: ClipboardWrites,
}

struct Slot {
    target: Weak<TargetLease>,
    session: Option<Arc<Session>>,
}

impl Slot {
    fn stop(self) -> Option<Arc<Session>> {
        let session = self.session?;
        session.collecting.store(false, Ordering::Release);
        Some(session)
    }
}

pub(crate) struct TargetLease {
    id: SessionId,
    host: Weak<References>,
}

impl Drop for TargetLease {
    fn drop(&mut self) {
        if let Some(host) = self.host.upgrade() {
            host.retire(self.id, Some(self));
        }
    }
}

impl References {
    pub(crate) fn bind_target(self: &Arc<Self>, id: SessionId) -> Arc<TargetLease> {
        let target = Arc::new(TargetLease {
            id,
            host: Arc::downgrade(self),
        });
        let slot = Slot {
            target: Arc::downgrade(&target),
            session: None,
        };
        let old = self.slots.lock().insert(id, slot);
        if let Some(old) = old {
            old.stop();
        }
        target
    }

    fn session(&self, id: SessionId) -> Option<Arc<Session>> {
        self.slots.lock().get(&id)?.session.clone()
    }

    fn retire(&self, id: SessionId, owner: Option<&TargetLease>) -> Option<Arc<Session>> {
        let mut slots = self.slots.lock();
        let slot = slots.get(&id)?;
        // The final Arc is already dropping, so upgrading its Weak would fail.
        if owner.is_some_and(|lease| !std::ptr::eq(slot.target.as_ptr(), lease)) {
            return None;
        }
        slots.remove(&id)?.stop()
    }

    pub(crate) fn discard_unpublished(
        &self,
        id: SessionId,
    ) -> futures_util::future::BoxFuture<'static, ()> {
        let Some(session) = self.retire(id, None) else {
            return Box::pin(async {});
        };
        let cleanup = crate::desktop_host::runtime::spawn_blocking(move || {
            let collector = std::mem::take(&mut session.data.lock().collector);
            collector.discard_unpublished();
        });
        Box::pin(async move {
            if let Err(error) = cleanup.await {
                log::warn!("[references] cancelled copy cleanup failed: {error}");
            }
        })
    }
}

#[cfg(windows)]
pub(crate) use windows::hide_cache;

pub(crate) struct RecordingLease(Arc<Session>);
pub(crate) struct StoppedCollection {
    session: Arc<Session>,
    snapshot: Option<FrozenClipboard>,
}
struct FrozenClipboard {
    revision: u64,
    elapsed_ms: u64,
    transcript_chars: Option<usize>,
    content: Result<Option<Content>, &'static str>,
}
fn anchor(session: &Session) -> Option<usize> {
    let backend = session.backend.upgrade()?;
    session
        .current()
        .then(|| backend.dictation_reference_anchor(session.id))
        .flatten()
}
fn refresh(session: &Session) {
    let Some(backend) = session.backend.upgrade() else {
        return;
    };
    if session.current() {
        backend.refresh_dictation_references(session.id);
    }
}
fn freeze_clipboard(
    session: &Session,
    mut sequence: impl FnMut() -> Option<u64>,
    read: impl FnOnce() -> Result<Option<Content>, &'static str>,
) -> Option<FrozenClipboard> {
    session.collecting.store(false, Ordering::Release);
    let revision = sequence()?;
    let transcript_chars = anchor(session);
    let elapsed_ms = session.data.lock().started.elapsed().as_millis() as u64;
    {
        let own = session.writes.0.lock();
        if *own > 0 {
            return None;
        }
    }
    let content = read();
    let own = session.writes.0.lock();
    if *own > 0 || sequence() != Some(revision) {
        return None;
    }
    Some(FrozenClipboard {
        revision,
        elapsed_ms,
        transcript_chars,
        content,
    })
}
impl RecordingLease {
    pub(crate) fn stop(self) -> Option<StoppedCollection> {
        let session = self.0.clone();
        if !session.current() {
            return None;
        }

        let snapshot = if authorized(&session) {
            freeze_clipboard(
                &session,
                crate::insertion::clipboard_sequence,
                clipboard_content,
            )
            .filter(|_| authorized(&session))
        } else {
            session.collecting.store(false, Ordering::Release);
            None
        };

        Some(StoppedCollection { session, snapshot })
    }
}
impl StoppedCollection {
    pub(crate) fn finish(self) {
        if let Some(snapshot) = self.snapshot {
            if !authorized(&self.session) {
                return;
            }
            let mut data = self.session.data.lock();
            let previous = data.collector.references.len();
            admit_content(
                &self.session,
                &mut data,
                snapshot.revision,
                snapshot.elapsed_ms,
                snapshot.content,
                true,
            );
            for reference in &mut data.collector.references[previous..] {
                reference.transcript_chars = snapshot.transcript_chars;
            }
        }
    }
}
impl Drop for RecordingLease {
    fn drop(&mut self) {
        self.0.collecting.store(false, Ordering::Release);
    }
}
impl References {
    pub(crate) fn start(
        self: &Arc<Self>,
        id: SessionId,
        backend: &Arc<openless_core::OpenLessBackend>,
    ) -> Option<RecordingLease> {
        let target = {
            let slots = self.slots.lock();
            let slot = slots.get(&id)?;
            if slot.session.is_some() {
                return None;
            }
            slot.target.upgrade()?
        };
        if !backend.dictation_references_enabled() {
            return None;
        }
        let baseline = crate::insertion::clipboard_sequence()?;
        let store = backend.reference_store()?.clone();
        let recording = self.attach(
            &target,
            Arc::downgrade(backend),
            Collection {
                store,
                started: Instant::now(),
                collector: Collector::default(),
                filter: ClipboardFilter::new(baseline),
                notice: None,
            },
        )?;
        let s = recording.0.clone();
        std::thread::spawn(move || {
            while s.collecting.load(Ordering::Acquire) {
                std::thread::sleep(std::time::Duration::from_millis(100));
                let Some(backend) = s.backend.upgrade() else {
                    break;
                };
                if !s.collecting.load(Ordering::Acquire)
                    || !backend.collecting_dictation_references(id)
                {
                    break;
                }
                poll(&s);
            }
            s.collecting.store(false, Ordering::Release);
        });
        Some(recording)
    }

    fn attach(
        self: &Arc<Self>,
        target: &TargetLease,
        backend: Weak<openless_core::OpenLessBackend>,
        collection: Collection,
    ) -> Option<RecordingLease> {
        // Native clipboard reads and storage setup run outside the registry lock.
        let mut slots = self.slots.lock();
        let slot = slots.get_mut(&target.id)?;
        if !std::ptr::eq(slot.target.as_ptr(), target) || slot.session.is_some() {
            return None;
        }
        let session = Arc::new(Session {
            id: target.id,
            host: Arc::downgrade(self),
            writes: self.writes.clone(),
            backend,
            notice_clock: Mutex::new(NoticeTimer::default()),
            collecting: AtomicBool::new(true),
            feedback: Mutex::new((0, None)),
            data: Mutex::new(collection),
        });
        slot.session = Some(session.clone());
        Some(RecordingLease(session))
    }
    pub(crate) fn enrich(&self, id: SessionId, text: String, duration_ms: u64) -> String {
        openless_core::dictation_references::enrich(&text, &self.list(id), duration_ms)
    }
    pub(crate) fn list(&self, id: SessionId) -> Vec<Reference> {
        let Some(session) = self.session(id) else {
            return Vec::new();
        };
        let mut references = session.data.lock().collector.references.clone();
        references.sort_by_key(|r| (r.elapsed_ms, r.sequence));
        for (i, reference) in references.iter_mut().enumerate() {
            reference.sequence = i as u32 + 1;
        }
        references
    }
    pub(crate) fn feedback(&self, id: SessionId) -> (u32, Option<String>) {
        let Some(session) = self.session(id) else {
            return (0, None);
        };
        let state = session.feedback.lock();
        let notice = session.notice_clock.lock().project(state.1.as_deref());
        (state.0, notice)
    }
}

impl TargetLease {
    fn session(&self) -> Option<Arc<Session>> {
        let host = self.host.upgrade()?;
        let slots = host.slots.lock();
        let slot = slots.get(&self.id)?;
        if !std::ptr::eq(slot.target.as_ptr(), self) {
            return None;
        }
        slot.session.clone()
    }
    pub(crate) fn active(&self) -> bool {
        self.session()
            .is_some_and(|s| !s.data.lock().collector.references.is_empty())
    }
    pub(crate) fn material_plan(
        &self,
        text: &str,
    ) -> Option<openless_core::text_delivery::material_delivery::ClipboardPlan> {
        use openless_core::text_delivery::material_delivery::{image_plan, ClipboardPlan};

        let session = self.session()?;
        let data = session.data.lock();
        let parts =
            openless_core::dictation_references::delivery_plan(text, &data.collector.references);
        Some(ClipboardPlan {
            parts: image_plan(parts)?,
            reference_revision: data.filter.observed_revision(),
        })
    }
}
use openless_core::dictation_references::ClipboardContent as Content;

#[cfg(target_os = "macos")]
use crate::insertion::owned_clipboard::read_reference as clipboard_content;
#[cfg(windows)]
use windows::read as clipboard_content;

fn poll(session: &Session) {
    let Some(revision) = crate::insertion::clipboard_sequence() else {
        return;
    };
    poll_revision(session, revision, false);
}

fn poll_revision(session: &Session, revision: u64, stopped: bool) {
    let transcript_chars = anchor(session);
    let mut s = session.data.lock();
    if !authorized(session)
        || (!stopped && !session.collecting.load(Ordering::Acquire))
        || s.filter.revision_seen(revision)
    {
        return;
    }
    if crate::insertion::clipboard_sequence() != Some(revision) {
        return;
    }
    let own = session.writes.0.lock();
    if *own > 0 {
        return;
    }
    drop(own);
    let content = clipboard_content();
    let own = session.writes.0.lock();
    if *own > 0 || crate::insertion::clipboard_sequence() != Some(revision) {
        return;
    }
    drop(own);
    if !authorized(session) || !stopped && !session.collecting.load(Ordering::Acquire) {
        return;
    }
    let elapsed_ms = s.started.elapsed().as_millis() as u64;
    let previous = s.collector.references.len();
    admit_content(session, &mut s, revision, elapsed_ms, content, stopped);
    for reference in &mut s.collector.references[previous..] {
        reference.transcript_chars = transcript_chars;
    }
    if s.collector.references.len() != previous {
        drop(s);
        refresh(session);
    }
}
fn admit_content(
    session: &Session,
    data: &mut Collection,
    revision: u64,
    elapsed_ms: u64,
    content: Result<Option<Content>, &'static str>,
    stopped: bool,
) -> bool {
    if !authorized(session) || !stopped && !session.collecting.load(Ordering::Acquire) {
        return false;
    }
    apply_content(data, revision, elapsed_ms, content);
    *session.feedback.lock() = (data.collector.references.len() as u32, data.notice.clone());
    true
}
fn apply_content(
    s: &mut Collection,
    revision: u64,
    elapsed_ms: u64,
    content: Result<Option<Content>, &'static str>,
) {
    match content {
        Ok(Some(content)) => collect_at(s, revision, elapsed_ms, content),
        Ok(None) => {
            s.filter.observe(revision, 0, 0, false);
        }
        Err("tooLarge") => collect_at(s, revision, elapsed_ms, Content::TooLarge),
        Err(notice) => {
            s.filter.observe(revision, 0, 0, false);
            s.notice = Some(notice.into());
        }
    }
}

#[cfg(test)]
fn collect(s: &mut Collection, revision: u64, content: Content) {
    collect_at(s, revision, s.started.elapsed().as_millis() as u64, content);
}
fn collect_at(s: &mut Collection, revision: u64, elapsed_ms: u64, content: Content) {
    let (hash, size) = content.fingerprint();
    match s.filter.observe(revision, hash, size, false) {
        FilterResult::TooLarge => {
            s.notice = Some("tooLarge".into());
            return;
        }
        FilterResult::Accept => {}
        _ => return,
    }
    s.notice = s.collector.capture(&s.store, elapsed_ms, content, None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    fn collection(store: ReferenceStore) -> Collection {
        Collection {
            store,
            started: Instant::now(),
            collector: Collector::default(),
            filter: ClipboardFilter::new(10),
            notice: None,
        }
    }
    fn authorized_backend(
        root: &std::path::Path,
    ) -> (
        Arc<openless_core::OpenLessBackend>,
        Arc<openless_core::PreferencesStore>,
    ) {
        openless_host_profiles::platform_policy::install().unwrap();
        let platform_profile =
            crate::build_identity::platform_profile().with_capabilities(Default::default());
        let repositories =
            openless_core::BackendRepositories::open(root, &platform_profile).unwrap();
        let preferences = repositories.preferences.clone();
        let mut value = preferences.get();
        value.dictation_references_enabled = true;
        preferences.set(value).unwrap();
        let backend = Arc::new(
            openless_core::OpenLessBackend::new_with_repositories(
                openless_core::BackendConfig {
                    data_dir: root.into(),
                    platform_profile,
                    ..Default::default()
                },
                openless_core::BackendDependencies::unsupported(),
                repositories,
            )
            .unwrap(),
        );
        (backend, preferences)
    }
    #[test]
    fn references_stop_freezes_last_copy_before_recorder_teardown_and_next_session() {
        crate::filesystem::install();
        let root = std::env::temp_dir().join(format!("references-stop-{}", uuid::Uuid::new_v4()));
        let store = ReferenceStore::open(&root, &root.join("cache")).unwrap();
        let (backend, preferences) = authorized_backend(&root.join("backend"));
        let host = Arc::new(References::default());
        let target = host.bind_target(SessionId::new());
        let recording = host
            .attach(
                &target,
                Arc::downgrade(&backend),
                collection(store.clone()),
            )
            .unwrap();
        let old = recording.0.clone();
        let revision = std::sync::atomic::AtomicU64::new(12345671);
        let snapshot = freeze_clipboard(
            &old,
            || Some(revision.load(Ordering::Acquire)),
            || {
                Ok(Some(Content::Text(
                    "last pre-stop copy\nkept in full".into(),
                )))
            },
        );
        assert!(!old.collecting.load(Ordering::Acquire));
        revision.store(12345672, Ordering::Release);
        let mut new = collection(store.clone());
        collect(
            &mut new,
            12345672,
            Content::Text("new recording only".into()),
        );
        StoppedCollection {
            session: old.clone(),
            snapshot,
        }
        .finish();
        let old_data = old.data.lock();
        assert_eq!(old_data.collector.references.len(), 1);
        assert_eq!(
            old_data.collector.references[0].inline.as_deref(),
            Some("last pre-stop copy\nkept in full")
        );
        assert_eq!(new.collector.references.len(), 1);
        assert_eq!(
            new.collector.references[0].inline.as_deref(),
            Some("new recording only")
        );
        drop(recording);
        drop(target);
        drop(old_data);
        drop(old);
        drop(backend);
        drop(preferences);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn references_revocation_after_read_or_before_flush_never_commits_new_material() {
        crate::filesystem::install();
        let root =
            std::env::temp_dir().join(format!("references-revoke-flush-{}", uuid::Uuid::new_v4()));
        let store = ReferenceStore::open(&root, &root.join("cache")).unwrap();
        let (backend, preferences) = authorized_backend(&root.join("backend"));
        let host = Arc::new(References::default());
        let target = host.bind_target(SessionId::new());
        let recording = host
            .attach(
                &target,
                Arc::downgrade(&backend),
                collection(store.clone()),
            )
            .unwrap();
        let session = recording.0.clone();
        collect(
            &mut session.data.lock(),
            11,
            Content::Text("already collected".into()),
        );
        let existing = session.data.lock().collector.references[0].path.clone();
        let snapshot = freeze_clipboard(
            &session,
            || Some(12),
            || Ok(Some(Content::Text("read before revocation".into()))),
        );
        assert!(snapshot.is_some());
        let mut value = preferences.get();
        value.dictation_references_enabled = false;
        preferences.set(value).unwrap();
        assert!(!admit_content(
            &session,
            &mut session.data.lock(),
            13,
            100,
            Ok(Some(Content::Text(
                "native read returned after revocation".into()
            ))),
            false
        ));
        StoppedCollection {
            session: session.clone(),
            snapshot,
        }
        .finish();
        assert_eq!(session.data.lock().collector.references.len(), 1);
        assert!(existing.exists());
        assert!(!authorized(&session));
        let written: Vec<_> = std::fs::read_dir(root.join("cache/copy"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "txt"))
            .collect();
        assert_eq!(written, [existing]);
        drop(recording);
        drop(target);
        drop(backend);
        drop(preferences);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn references_revoked_recording_never_flushes_a_new_clipboard_value() {
        crate::filesystem::install();
        let root =
            std::env::temp_dir().join(format!("references-revoked-{}", uuid::Uuid::new_v4()));
        openless_host_profiles::platform_policy::install().unwrap();
        let platform_profile =
            crate::build_identity::platform_profile().with_capabilities(Default::default());
        let repositories =
            openless_core::BackendRepositories::open(&root, &platform_profile).unwrap();
        let mut preferences = repositories.preferences.get();
        preferences.dictation_references_enabled = false;
        repositories.preferences.set(preferences).unwrap();
        let backend = Arc::new(
            openless_core::OpenLessBackend::new_with_repositories(
                openless_core::BackendConfig {
                    data_dir: root.clone(),
                    platform_profile,
                    ..Default::default()
                },
                openless_core::BackendDependencies::unsupported(),
                repositories,
            )
            .unwrap(),
        );
        assert!(!backend.dictation_references_enabled());
        let store = ReferenceStore::open(&root, &root.join("cache")).unwrap();
        let host = Arc::new(References::default());
        let target = host.bind_target(SessionId::new());
        let recording = host
            .attach(
                &target,
                Arc::downgrade(&backend),
                collection(store.clone()),
            )
            .unwrap();
        let s = recording.0.clone();
        let stopped = recording.stop().unwrap();
        assert!(stopped.snapshot.is_none());
        assert!(!s.collecting.load(Ordering::Acquire));
        stopped.finish();
        assert!(s.data.lock().collector.references.is_empty());
        drop(target);
        drop(backend);
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn references_host_clipboard_without_intent_images_files_limits_and_feedback() {
        crate::filesystem::install();
        let root = std::env::temp_dir().join(format!("references-host-{}", uuid::Uuid::new_v4()));
        let store = ReferenceStore::open(&root, &root.join("cache")).unwrap();
        let mut s = collection(store.clone());
        collect(&mut s, 10, Content::Text("baseline".into()));
        assert!(s.collector.references.is_empty());
        collect(&mut s, 11, Content::Text("menu copy".into()));
        collect(&mut s, 12, Content::Text("menu copy".into()));
        assert_eq!(s.collector.references.len(), 1);
        let image = include_bytes!("../../../shared/assets/desktop/32x32.png").to_vec();
        collect(&mut s, 13, Content::Image(image.clone(), "png"));
        assert_eq!(
            std::fs::read(&s.collector.references[1].path).unwrap(),
            image
        );
        assert_eq!(
            s.collector.references[1].kind,
            ReferenceKind::ClipboardImage
        );
        let file = root.join("original.txt");
        std::fs::write(&file, b"original").unwrap();
        collect(&mut s, 14, Content::Files(vec![file.clone(), root.clone()]));
        assert_eq!(s.collector.references.len(), 4);
        assert_ne!(s.collector.references[2].path, file);
        assert_eq!(
            std::fs::read(&s.collector.references[2].path).unwrap(),
            b"original"
        );
        assert_eq!(s.collector.references[3].kind, ReferenceKind::Directory);
        assert!(s.notice.is_none());
        collect(&mut s, 15, Content::TooLarge);
        assert_eq!(s.notice.as_deref(), Some("tooLarge"));
        assert_eq!(s.collector.references.len(), 4);
        let mut full = collection(s.store.clone());
        for _ in 0..5 {
            let mut reference = s.collector.references[1].clone();
            reference.size = MAX_BYTES;
            full.collector.push(reference).unwrap();
        }
        collect(&mut full, 11, Content::Text("session byte overflow".into()));
        assert_eq!(full.collector.references.len(), 5);
        assert_eq!(full.notice.as_deref(), Some("tooLarge"));
        for i in 4..MAX_REFERENCES {
            collect(&mut s, 16 + i as u64, Content::Text(format!("item {i}")));
        }
        collect(&mut s, 100, Content::Text("overflow".into()));
        assert_eq!(s.collector.references.len(), MAX_REFERENCES);
        assert_eq!(s.notice.as_deref(), Some("tooLarge"));
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn references_host_overlapping_sessions_keep_owned_results_and_empty_identity() {
        crate::filesystem::install();
        let root = tempfile::tempdir().unwrap();
        let store = ReferenceStore::open(root.path(), &root.path().join("cache")).unwrap();
        let a = SessionId::new();
        let b = SessionId::new();
        let mut old = collection(store.clone());
        old.collector
            .push(Reference {
                kind: ReferenceKind::File,
                elapsed_ms: 1,
                sequence: 0,
                path: PathBuf::from("/original-A.log"),
                source: "clipboard".into(),
                size: 2,
                name: "A".into(),
                original_url: None,
                inline: None,
                transcript_chars: None,
                original_only: true,
            })
            .unwrap();
        let host = Arc::new(References::default());
        let first = host.bind_target(a);
        let second = host.bind_target(b);
        let recording = host.attach(&first, Weak::new(), old).unwrap();
        let next = host
            .attach(&second, Weak::new(), collection(store.clone()))
            .unwrap();
        assert!(first.active());
        assert!(!second.active());
        assert_eq!(
            host.enrich(b, "  exact\r\n🙂".into(), 20).as_bytes(),
            b"  exact\r\n\xf0\x9f\x99\x82"
        );
        assert_eq!(
            host.enrich(SessionId::new(), "disabled\r\n".into(), 20),
            "disabled\r\n"
        );
        drop(recording);
        assert!(host
            .enrich(a, "First.".into(), 20)
            .contains("original-A.log"));
        assert!(next.0.collecting.load(Ordering::Acquire));
        drop(first);
        assert!(host.list(a).is_empty());
        assert!(next.0.current());
    }

    #[test]
    fn references_host_replacement_survives_late_recording_and_target_release() {
        crate::filesystem::install();
        let root = std::env::temp_dir().join(format!("references-host-{}", uuid::Uuid::new_v4()));
        let store = ReferenceStore::open(&root, &root.join("cache")).unwrap();
        let (backend, preferences) = authorized_backend(&root.join("backend"));
        let host = Arc::new(References::default());
        let id = SessionId::new();
        let old = host.bind_target(id);
        let pending = host
            .attach(
                &old,
                Arc::downgrade(&backend),
                collection(store.clone()),
            )
            .unwrap();
        let late = StoppedCollection {
            session: pending.0.clone(),
            snapshot: freeze_clipboard(
                &pending.0,
                || Some(11),
                || Ok(Some(Content::Text("old".into()))),
            ),
        };

        let target = host.bind_target(id);
        let active = host
            .attach(
                &target,
                Arc::downgrade(&backend),
                collection(store.clone()),
            )
            .unwrap();
        drop(pending);
        assert!(active.0.collecting.load(Ordering::Acquire));
        late.finish();
        assert!(host.list(id).is_empty());
        drop(old);
        let image = include_bytes!("../../../shared/assets/desktop/32x32.png").to_vec();
        let snapshot = freeze_clipboard(
            &active.0,
            || Some(42),
            || Ok(Some(Content::Image(image, "png"))),
        );
        StoppedCollection {
            session: active.0.clone(),
            snapshot,
        }
        .finish();
        drop(active);
        assert_eq!(host.feedback(id), (1, None));
        let text = host.enrich(id, "Image.".into(), 100);
        let plan = target.material_plan(&text).unwrap();
        assert_eq!(plan.reference_revision, 42);
        assert!(plan
            .parts
            .iter()
            .any(|part| matches!(part, DeliveryPart::Image { .. })));
        drop(target);
        assert_eq!(host.feedback(id), (0, None));
        assert!(host.list(id).is_empty());
        drop(backend);
        drop(preferences);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn references_clipboard_clones_share_nested_writes_but_other_hosts_do_not() {
        crate::filesystem::install();
        let root = tempfile::tempdir().unwrap();
        let store = ReferenceStore::open(root.path(), &root.path().join("cache")).unwrap();
        let first = crate::insertion::Clipboard::new();
        let shared = first.clone();
        let second = crate::insertion::Clipboard::new();
        let id = SessionId::new();
        let left = first.references.bind_target(id);
        let right = second.references.bind_target(id);
        let a = shared
            .references
            .attach(&left, Weak::new(), collection(store.clone()))
            .unwrap();
        let b = second
            .references
            .attach(&right, Weak::new(), collection(store.clone()))
            .unwrap();
        let outer = first.references.writes.begin();
        let inner = shared.references.writes.begin();
        assert!(freeze_clipboard(&b.0, || Some(11), || Ok(None)).is_some());
        drop(inner);
        assert!(freeze_clipboard(&a.0, || Some(12), || panic!("own write")).is_none());
        drop(outer);
        assert!(freeze_clipboard(&a.0, || Some(13), || Ok(None)).is_some());
        drop(left);
        assert!(b.0.current());
        let host = Arc::downgrade(&second.references);
        drop(second);
        assert!(host.upgrade().is_none());
        assert!(!b.0.current());
    }
}
