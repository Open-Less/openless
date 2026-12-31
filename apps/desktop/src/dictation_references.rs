use openless_core::{dictation_references::*, SessionId};
use parking_lot::Mutex;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
mod windows_formats;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock,
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};

static WRITE_DEPTH: Mutex<usize> = Mutex::new(0);

pub(crate) struct SelfWrite;

pub(crate) fn self_write() -> SelfWrite {
    *WRITE_DEPTH.lock() += 1;
    SelfWrite
}
impl Drop for SelfWrite {
    fn drop(&mut self) {
        *WRITE_DEPTH.lock() -= 1;
    }
}
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
struct Session {
    backend: std::sync::Weak<openless_core::OpenLessBackend>,
    notice_clock: Mutex<NoticeTimer>,
    collecting: AtomicBool,
    feedback: Mutex<(u32, Option<String>)>,
    data: Mutex<Collection>,
}
fn authorized(session: &Session) -> bool {
    session
        .backend
        .upgrade()
        .is_some_and(|backend| backend.dictation_references_enabled())
        && sessions()
            .lock()
            .values()
            .any(|current| std::ptr::eq(current.as_ref(), session))
}
struct Collection {
    dir: PathBuf,
    started: Instant,
    collector: Collector,
    filter: ClipboardFilter,
    notice: Option<String>,
}
static SESSIONS: OnceLock<Mutex<HashMap<SessionId, Arc<Session>>>> = OnceLock::new();
fn sessions() -> &'static Mutex<HashMap<SessionId, Arc<Session>>> {
    SESSIONS.get_or_init(Default::default)
}
fn session(id: SessionId) -> Option<Arc<Session>> {
    sessions().lock().get(&id).cloned()
}
static TARGETS: std::sync::LazyLock<Mutex<HashMap<SessionId, std::sync::Weak<TargetLease>>>> =
    std::sync::LazyLock::new(Default::default);

pub(crate) struct TargetLease(SessionId);

fn retire(id: SessionId) -> Option<Arc<Session>> {
    TARGETS.lock().remove(&id);
    let session = sessions().lock().remove(&id)?;
    session.collecting.store(false, Ordering::Release);
    Some(session)
}

impl Drop for TargetLease {
    fn drop(&mut self) {
        retire(self.0);
    }
}

pub(crate) fn discard_unpublished(id: SessionId) -> futures_util::future::BoxFuture<'static, ()> {
    let Some(session) = retire(id) else {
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

pub(crate) fn bind_target(id: SessionId) -> Arc<TargetLease> {
    let lease = Arc::new(TargetLease(id));
    TARGETS.lock().insert(id, Arc::downgrade(&lease));
    lease
}

/// The dictation-reference copy root is the resolved `references_dir`.
fn copy_root(paths: &crate::persistence::layout::AppPaths) -> PathBuf {
    paths.references_dir.clone()
}

fn copy_root_dir() -> Option<PathBuf> {
    let references = copy_root(crate::persistence::app_paths());
    #[cfg(windows)]
    {
        windows::copy_root(&references).ok()
    }
    #[cfg(not(windows))]
    {
        Some(references)
    }
}

#[cfg(test)]
#[test]
fn references_copy_root_comes_from_the_resolved_references_directory() {
    let root = std::env::temp_dir().join(format!("references-root-{}", uuid::Uuid::new_v4()));
    let paths = crate::persistence::layout::AppPaths::for_test(&root);
    assert_eq!(copy_root(&paths), paths.references_dir.clone());
    assert_eq!(copy_root(&paths), root.join("cache").join("References"));
}

fn store() -> Option<ReferenceStore> {
    static STORE: OnceLock<Option<ReferenceStore>> = OnceLock::new();
    STORE
        .get_or_init(|| {
            let root = copy_root_dir()?;
            ReferenceStore::for_process(root)
                .map_err(|e| log::warn!("[references] startup: {e}"))
                .ok()
        })
        .clone()
}
pub(crate) struct RecordingLease {
    id: SessionId,
}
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
    let id = sessions()
        .lock()
        .iter()
        .find_map(|(id, current)| std::ptr::eq(current.as_ref(), session).then_some(*id))?;
    backend.dictation_reference_anchor(id)
}
fn refresh(session: &Session) {
    let Some(backend) = session.backend.upgrade() else {
        return;
    };
    let id = sessions()
        .lock()
        .iter()
        .find_map(|(id, current)| std::ptr::eq(current.as_ref(), session).then_some(*id));
    if let Some(id) = id {
        backend.refresh_dictation_references(id);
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
        let own = WRITE_DEPTH.lock();
        if *own > 0 {
            return None;
        }
    }
    let content = read();
    let own = WRITE_DEPTH.lock();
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
        let session = session(self.id)?;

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
            let _ = ReferenceStore::save_references(&data.dir, &data.collector.references);
        }
    }
}
impl Drop for RecordingLease {
    fn drop(&mut self) {
        if let Some(s) = session(self.id) {
            s.collecting.store(false, Ordering::Release);
        }
    }
}
pub(crate) fn start(
    id: SessionId,
    backend: &Arc<openless_core::OpenLessBackend>,
) -> Option<RecordingLease> {
    let _target = TARGETS.lock().remove(&id)?.upgrade()?;
    if !backend.dictation_references_enabled() {
        return None;
    }
    let baseline = crate::insertion::clipboard_sequence()?;
    let dir = store()?.begin(&id.to_string(), now_ms()).ok()?;
    let s = Arc::new(Session {
        backend: Arc::downgrade(backend),
        notice_clock: Mutex::new(NoticeTimer::default()),
        collecting: AtomicBool::new(true),
        feedback: Mutex::new((0, None)),
        data: Mutex::new(Collection {
            dir,
            started: Instant::now(),
            collector: Collector::default(),
            filter: ClipboardFilter::new(baseline),
            notice: None,
        }),
    });
    sessions().lock().insert(id, Arc::clone(&s));
    let weak = Arc::downgrade(backend);
    std::thread::spawn(move || {
        #[cfg(windows)]
        {
            if windows_event_driven_reference_loop(&s, &weak, id) {
                s.collecting.store(false, Ordering::Release);
                return;
            }
        }
        while s.collecting.load(Ordering::Acquire) {
            std::thread::sleep(std::time::Duration::from_millis(100));
            let Some(backend) = weak.upgrade() else {
                break;
            };
            if !s.collecting.load(Ordering::Acquire) || !backend.collecting_dictation_references(id)
            {
                break;
            }
            poll(&s);
        }
        s.collecting.store(false, Ordering::Release);
    });
    Some(RecordingLease { id })
}

/// Heartbeat re-checking stop conditions while the clipboard listener is quiet.
#[cfg(any(windows, test))]
const CLIPBOARD_HEARTBEAT_MS: u64 = 100;
/// Debounce window merging a burst of copies into one snapshot (task window 50-100ms).
#[cfg(any(windows, test))]
const CLIPBOARD_DEBOUNCE_MS: u64 = 60;

/// Pure decision for one worker-loop iteration of the Windows clipboard
/// collection path.
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CollectionAction {
    /// Stop conditions met: leave the worker loop immediately.
    Exit,
    /// Capture one merged snapshot of the latest clipboard revision.
    Poll,
    /// Nothing new to capture: keep waiting on the notifier.
    Wait,
}

/// Pure debounce state machine for the event-driven reference collector.
///
/// `observed` tracks the latest notifier sequence seen (used as the wait
/// baseline so bursts never spin-wait), `consumed` records the sequence
/// captured by the most recent snapshot, and `debouncing` marks the open
/// merge window after the first change.
#[cfg(any(windows, test))]
#[derive(Debug)]
struct ClipboardCollector {
    observed: u64,
    consumed: u64,
    debouncing: bool,
}

#[cfg(any(windows, test))]
impl ClipboardCollector {
    fn new(seq: u64) -> Self {
        Self {
            observed: seq,
            consumed: seq,
            debouncing: false,
        }
    }

    fn wait_ms(&self) -> u64 {
        if self.debouncing {
            CLIPBOARD_DEBOUNCE_MS
        } else {
            CLIPBOARD_HEARTBEAT_MS
        }
    }

    fn observe(
        &mut self,
        seq: u64,
        changed: bool,
        collecting: bool,
        backend_collecting: bool,
        notifier_alive: bool,
    ) -> CollectionAction {
        if !collecting || !backend_collecting {
            return CollectionAction::Exit;
        }
        self.observed = seq;
        if changed {
            // First change opens the merge window; later changes inside it are
            // folded into the same snapshot instead of re-extending forever.
            self.debouncing = true;
            return CollectionAction::Wait;
        }
        if self.debouncing {
            // The window expired quietly: capture one merged snapshot and
            // record the consumed sequence.
            self.debouncing = false;
            self.consumed = seq;
            return CollectionAction::Poll;
        }
        if notifier_alive {
            // Healthy listener: a quiet heartbeat must not touch the store.
            return CollectionAction::Wait;
        }
        // Listener unavailable: degrade to the original 100ms polling loop.
        self.consumed = seq;
        CollectionAction::Poll
    }
}

/// Runs the event-driven collection loop on Windows. Returns false when the
/// process-wide clipboard listener is unavailable so the caller falls back to
/// the classic 100ms polling loop.
#[cfg(windows)]
fn windows_event_driven_reference_loop(
    s: &Session,
    weak: &std::sync::Weak<openless_core::OpenLessBackend>,
    id: SessionId,
) -> bool {
    if !windows::clipboard_notifier_available() {
        return false;
    }
    let mut collector = ClipboardCollector::new(windows::clipboard_notify_seq());
    loop {
        let changed = windows::clipboard_wait_since(
            collector.observed,
            std::time::Duration::from_millis(collector.wait_ms()),
        );
        let Some(backend) = weak.upgrade() else {
            return true;
        };
        let collecting = s.collecting.load(Ordering::Acquire);
        let backend_collecting = backend.collecting_dictation_references(id);
        if !collecting || !backend_collecting {
            return true;
        }
        let seq = windows::clipboard_notify_seq();
        match collector.observe(
            seq,
            changed || seq != collector.observed,
            collecting,
            backend_collecting,
            windows::clipboard_notifier_alive(),
        ) {
            CollectionAction::Exit => return true,
            CollectionAction::Poll => poll(s),
            CollectionAction::Wait => {}
        }
    }
}
pub(crate) fn active(id: SessionId) -> bool {
    session(id).is_some_and(|s| !s.data.lock().collector.references.is_empty())
}
pub(crate) fn enrich(id: SessionId, text: String, duration_ms: u64) -> String {
    openless_core::dictation_references::enrich(&text, &references(id), duration_ms)
}
pub(crate) fn references(id: SessionId) -> Vec<Reference> {
    let Some(session) = session(id) else {
        return Vec::new();
    };
    let mut references = session.data.lock().collector.references.clone();
    references.sort_by_key(|r| (r.elapsed_ms, r.sequence));
    for (i, reference) in references.iter_mut().enumerate() {
        reference.sequence = i as u32 + 1;
    }
    references
}
pub(crate) fn delivery_plan(id: SessionId, text: &str) -> Vec<DeliveryPart> {
    let Some(session) = session(id) else {
        return vec![DeliveryPart::Text(text.into())];
    };
    let data = session.data.lock();
    openless_core::dictation_references::delivery_plan(text, &data.collector.references)
}
pub(crate) fn feedback(id: SessionId) -> (u32, Option<String>) {
    let Some(session) = session(id) else {
        return (0, None);
    };
    let state = session.feedback.lock();
    let notice = session.notice_clock.lock().project(state.1.as_deref());
    (state.0, notice)
}
use openless_core::dictation_references::ClipboardContent as Content;

#[cfg(windows)]
fn clipboard_content() -> Result<Option<Content>, &'static str> {
    if crate::insertion::owned_clipboard::is_own_offer() {
        return Ok(None);
    }
    windows::read()
}

#[cfg(target_os = "macos")]
fn clipboard_content() -> Result<Option<Content>, &'static str> {
    if crate::insertion::owned_clipboard::is_own_offer() {
        return Ok(None);
    }
    use objc2::{
        msg_send,
        rc::autoreleasepool,
        runtime::{AnyClass, AnyObject},
    };
    use objc2_foundation::NSString;
    autoreleasepool(|_| unsafe {
        let class = AnyClass::get("NSPasteboard").ok_or("captureFailed")?;
        let board: *mut AnyObject = msg_send![class, generalPasteboard];
        if board.is_null() {
            return Err("captureFailed");
        }
        let items: *mut AnyObject = msg_send![board, pasteboardItems];
        let mut files = Vec::new();
        if !items.is_null() {
            let count: usize = msg_send![items, count];
            for i in 0..count {
                let item: *mut AnyObject = msg_send![items, objectAtIndex: i];
                let value: *mut NSString =
                    msg_send![item, stringForType: &*NSString::from_str("public.file-url")];
                if !value.is_null() {
                    if let Ok(url) = url::Url::parse(&(&*value).to_string()) {
                        if let Ok(path) = url.to_file_path() {
                            files.push(path);
                        }
                    }
                    if files.len() > MAX_REFERENCES {
                        return Ok(Some(Content::TooLarge));
                    }
                }
            }
        }
        if !files.is_empty() {
            return Ok(Some(Content::Files(files)));
        }
        for (ty, ext) in [
            ("public.png", "png"),
            ("public.tiff", "tiff"),
            ("public.jpeg", "jpg"),
        ] {
            let data: *mut AnyObject = msg_send![board, dataForType: &*NSString::from_str(ty)];
            if data.is_null() {
                continue;
            }
            let length: usize = msg_send![data, length];
            if length as u64 > MAX_BYTES {
                return Ok(Some(Content::TooLarge));
            }
            let bytes: *const std::ffi::c_void = msg_send![data, bytes];
            if !bytes.is_null() && length > 0 {
                return Ok(Some(Content::Image(
                    std::slice::from_raw_parts(bytes.cast::<u8>(), length).to_vec(),
                    ext,
                )));
            }
            return Err("captureFailed");
        }
        let ty = NSString::from_str("public.utf8-plain-text");
        let data: *mut AnyObject = msg_send![board, dataForType: &*ty];
        if !data.is_null() {
            let length: usize = msg_send![data, length];
            if length as u64 > MAX_BYTES {
                return Ok(Some(Content::TooLarge));
            }
        }
        let text: *mut NSString = msg_send![board, stringForType: &*ty];
        Ok(if text.is_null() {
            None
        } else {
            Some(Content::Text((&*text).to_string()))
        })
    })
}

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
    let own = WRITE_DEPTH.lock();
    if *own > 0 {
        return;
    }
    drop(own);
    if crate::insertion::owned_clipboard::is_own_offer() {
        s.filter.observe(revision, 0, 0, true);
        return;
    }
    let content = clipboard_content();
    let own = WRITE_DEPTH.lock();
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
        let _ = ReferenceStore::save_references(&s.dir, &s.collector.references);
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
    s.notice = s.collector.capture(&s.dir, elapsed_ms, content);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn collection(dir: PathBuf) -> Collection {
        Collection {
            dir,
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
        let store = ReferenceStore::new(root.clone()).unwrap();
        let (backend, preferences) = authorized_backend(&root.join("backend"));
        let old = Arc::new(Session {
            backend: Arc::downgrade(&backend),
            notice_clock: Mutex::new(NoticeTimer::default()),
            collecting: AtomicBool::new(true),
            feedback: Mutex::new((0, None)),
            data: Mutex::new(collection(store.begin("old", 0).unwrap())),
        });
        let id = SessionId::new();
        sessions().lock().insert(id, old.clone());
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
        let mut new = collection(store.begin("new", 0).unwrap());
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
        sessions().lock().remove(&id);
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
        let store = ReferenceStore::new(root.clone()).unwrap();
        let (backend, preferences) = authorized_backend(&root.join("backend"));
        let session = Arc::new(Session {
            backend: Arc::downgrade(&backend),
            notice_clock: Mutex::new(NoticeTimer::default()),
            collecting: AtomicBool::new(true),
            feedback: Mutex::new((0, None)),
            data: Mutex::new(collection(store.begin("recording", 0).unwrap())),
        });
        let id = SessionId::new();
        sessions().lock().insert(id, session.clone());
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
        assert!(!session.data.lock().dir.join(".copy2.txt").exists());
        sessions().lock().remove(&id);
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
        let id = SessionId::new();
        let s = Arc::new(Session {
            backend: Arc::downgrade(&backend),
            notice_clock: Mutex::new(NoticeTimer::default()),
            collecting: AtomicBool::new(true),
            feedback: Mutex::new((0, None)),
            data: Mutex::new(collection(PathBuf::new())),
        });
        sessions().lock().insert(id, s.clone());
        let stopped = RecordingLease { id }.stop().unwrap();
        assert!(stopped.snapshot.is_none());
        assert!(!s.collecting.load(Ordering::Acquire));
        stopped.finish();
        assert!(s.data.lock().collector.references.is_empty());
        sessions().lock().remove(&id);
        drop(backend);
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn references_host_clipboard_without_intent_images_files_limits_and_feedback() {
        crate::filesystem::install();
        let root = std::env::temp_dir().join(format!("references-host-{}", uuid::Uuid::new_v4()));
        let store = ReferenceStore::new(root.clone()).unwrap();
        let mut s = collection(store.begin("test", 0).unwrap());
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
        let mut full = collection(s.dir.clone());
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
        let a = SessionId::new();
        let b = SessionId::new();
        let mut old = collection(PathBuf::new());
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
        sessions().lock().insert(
            a,
            Arc::new(Session {
                backend: Default::default(),
                notice_clock: Mutex::new(NoticeTimer::default()),
                collecting: AtomicBool::new(false),
                feedback: Mutex::new((1, None)),
                data: Mutex::new(old),
            }),
        );
        sessions().lock().insert(
            b,
            Arc::new(Session {
                backend: Default::default(),
                notice_clock: Mutex::new(NoticeTimer::default()),
                collecting: AtomicBool::new(true),
                feedback: Mutex::new((0, None)),
                data: Mutex::new(collection(PathBuf::new())),
            }),
        );
        assert!(active(a));
        assert!(!active(b));
        assert_eq!(
            enrich(b, "  exact\r\n🙂".into(), 20).as_bytes(),
            b"  exact\r\n\xf0\x9f\x99\x82"
        );
        assert_eq!(
            enrich(SessionId::new(), "disabled\r\n".into(), 20),
            "disabled\r\n"
        );
        assert!(enrich(a, "First.".into(), 20).contains("original-A.log"));
        drop(RecordingLease { id: a });
        assert!(session(b).unwrap().collecting.load(Ordering::Acquire));
        sessions().lock().remove(&a);
        sessions().lock().remove(&b);
    }

    // Pure state machine tests for the Windows event-driven clipboard
    // collector (no FFI, no real clipboard, no windows module involved).

    #[test]
    fn windows_clipboard_burst_merges_into_a_single_snapshot() {
        let mut collector = ClipboardCollector::new(7);
        // A copy arrives: the first change only opens the debounce window.
        assert_eq!(
            collector.observe(8, true, true, true, true),
            CollectionAction::Wait
        );
        assert!(collector.debouncing);
        // Two more revisions land inside the window: still merged, no poll.
        assert_eq!(
            collector.observe(9, true, true, true, true),
            CollectionAction::Wait
        );
        assert_eq!(
            collector.observe(10, true, true, true, true),
            CollectionAction::Wait
        );
        assert_eq!(collector.consumed, 7);
        // The window expires quietly: exactly one poll, consuming the latest seq.
        assert_eq!(
            collector.observe(10, false, true, true, true),
            CollectionAction::Poll
        );
        assert!(!collector.debouncing);
        assert_eq!(collector.consumed, 10);
        assert_eq!(collector.observed, 10);
    }

    #[test]
    fn windows_clipboard_idle_heartbeat_skips_polling_while_listener_is_alive() {
        let mut collector = ClipboardCollector::new(41);
        for _ in 0..5 {
            assert_eq!(
                collector.observe(41, false, true, true, true),
                CollectionAction::Wait
            );
            assert_eq!(collector.consumed, 41);
        }
    }

    #[test]
    fn windows_clipboard_degraded_listener_falls_back_to_heartbeat_polling() {
        let mut collector = ClipboardCollector::new(0);
        // Without a live listener the heartbeat must keep polling like the
        // original 100ms loop so the feature never silently dies.
        assert_eq!(
            collector.observe(0, false, true, true, false),
            CollectionAction::Poll
        );
        assert_eq!(
            collector.observe(3, false, true, true, false),
            CollectionAction::Poll
        );
        assert_eq!(collector.consumed, 3);
    }

    #[test]
    fn windows_clipboard_stop_conditions_exit_without_polling() {
        let mut collector = ClipboardCollector::new(5);
        assert_eq!(
            collector.observe(6, true, false, true, true),
            CollectionAction::Exit
        );
        assert_eq!(
            collector.observe(6, false, true, false, true),
            CollectionAction::Exit
        );
        // A pending debounce window must not delay the exit either.
        assert_eq!(
            collector.observe(6, true, true, true, true),
            CollectionAction::Wait
        );
        assert_eq!(
            collector.observe(6, false, true, false, true),
            CollectionAction::Exit
        );
    }

    #[test]
    fn windows_clipboard_wait_window_debounce_is_shorter_than_heartbeat() {
        let mut collector = ClipboardCollector::new(1);
        assert_eq!(collector.wait_ms(), CLIPBOARD_HEARTBEAT_MS);
        assert_eq!(
            collector.observe(2, true, true, true, true),
            CollectionAction::Wait
        );
        assert_eq!(collector.wait_ms(), CLIPBOARD_DEBOUNCE_MS);
        assert_eq!(
            collector.observe(2, false, true, true, true),
            CollectionAction::Poll
        );
        assert_eq!(collector.wait_ms(), CLIPBOARD_HEARTBEAT_MS);
        const { assert!(CLIPBOARD_DEBOUNCE_MS <= CLIPBOARD_HEARTBEAT_MS); }
    }
}
