//! Recording-owned clipboard collection. Native reads and file IO never hold the session map.
use openless_core::{dictation_references::*, SessionId};
use parking_lot::Mutex;
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock,
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Default)]
struct OwnWrites {
    depth: usize,
    revisions: VecDeque<u64>,
}
static WRITES: OnceLock<Mutex<OwnWrites>> = OnceLock::new();
fn writes() -> &'static Mutex<OwnWrites> {
    WRITES.get_or_init(Default::default)
}
pub(crate) struct SelfWrite;
impl SelfWrite {
    /// Call only after a successful actual write, or a stable observed synthetic
    /// copy. Merely holding/dropping the suppression guard claims no revision.
    pub(crate) fn commit_revision(&self, revision: Option<u64>) {
        if let Some(revision) = revision {
            let mut writes = writes().lock();
            writes.revisions.push_back(revision);
            while writes.revisions.len() > 256 {
                writes.revisions.pop_front();
            }
        }
    }
}
pub(crate) fn self_write() -> SelfWrite {
    // Also track writes that overlap recording startup (before a session exists).
    writes().lock().depth += 1;
    SelfWrite
}
impl Drop for SelfWrite {
    fn drop(&mut self) {
        let mut writes = writes().lock();
        writes.depth = writes.depth.saturating_sub(1);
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
        .is_some_and(|backend| backend.get_preferences().dictation_references_enabled)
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
static TARGETS: OnceLock<Mutex<VecDeque<SessionId>>> = OnceLock::new();
fn targets() -> &'static Mutex<VecDeque<SessionId>> {
    TARGETS.get_or_init(Default::default)
}
pub(crate) fn bind_target(id: SessionId) {
    let mut targets = targets().lock();
    targets.push_back(id);
    while targets.len() > 256 {
        targets.pop_front();
    }
}
fn copy_root_dir() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
    {
        return Some(home.join("openless").join("copy"));
    }
    crate::persistence::data_dir()
        .ok()
        .map(|dir| dir.join("copy"))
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
pub(crate) fn cleanup() {
    // Initialized once by setup, after the single-instance plugin. Retirement
    // only releases session memory; all copies retain the process store lease.
    let _ = store();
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
        let own = writes().lock();
        if own.depth > 0 {
            return None;
        }
    }
    let content = read();
    let own = writes().lock();
    if own.depth > 0 || sequence() != Some(revision) {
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
        // Only persist the frozen value here. Recorder teardown and a new
        // recording may already have changed the global clipboard.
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
    let bound = {
        let mut targets = targets().lock();
        let bound = targets.contains(&id);
        targets.retain(|target| *target != id);
        bound
    };
    if !bound || !backend.get_preferences().dictation_references_enabled {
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
        while s.collecting.load(Ordering::Acquire) {
            std::thread::sleep(std::time::Duration::from_millis(100));
            let Some(backend) = weak.upgrade() else {
                break;
            };
            if !backend.get_preferences().dictation_references_enabled {
                break;
            }
            let live = backend.snapshot().dictation;
            if live.session_id != Some(id)
                || !matches!(
                    live.phase,
                    openless_core::DictationPhase::Starting
                        | openless_core::DictationPhase::Recording
                )
            {
                break;
            }

            poll(&s);
        }
        s.collecting.store(false, Ordering::Release);
    });
    Some(RecordingLease { id })
}
pub(crate) fn active(id: SessionId) -> bool {
    session(id).is_some_and(|s| !s.data.lock().collector.references.is_empty())
}
pub(crate) fn discard_capture_revision(revision: u64) {
    // Synthetic Ctrl/Cmd+C is a request to another process, not an attributable
    // OpenLess write. If its conditional restoration failed, drop that ambiguous
    // capture with visible failure feedback; never register a user revision as own.
    let live = sessions().lock().values().cloned().collect::<Vec<_>>();
    for session in live
        .into_iter()
        .filter(|s| s.collecting.load(Ordering::Acquire))
    {
        let mut data = session.data.lock();
        data.filter.observe(revision, 0, 0, false);
        data.notice = Some("captureFailed".into());
        *session.feedback.lock() = (data.collector.references.len() as u32, data.notice.clone());
    }
}
pub(crate) fn retire(id: SessionId) {
    targets().lock().retain(|target| *target != id);
    if let Some(s) = sessions().lock().remove(&id) {
        s.collecting.store(false, Ordering::Release);
    }
    cleanup();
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
pub(crate) fn project(payload: &mut crate::types::CapsulePayload) {
    let s = sessions().lock().iter().find_map(|(id, s)| {
        (payload.session_id.as_deref() == Some(id.to_string().as_str())).then(|| Arc::clone(s))
    });
    if let Some(s) = s {
        // Feedback must not wait on native reads / a slow filesystem.
        let feedback = s.feedback.lock();
        payload.reference_count = feedback.0;
        payload.reference_notice = s.notice_clock.lock().project(feedback.1.as_deref());
    }
}
pub(crate) fn notice_meta(id: &str) -> Option<(String, u64)> {
    let session = session(SessionId::from_uuid(uuid::Uuid::parse_str(id).ok()?))?;
    let clock = session.notice_clock.lock();
    Some((clock.id()?.to_owned(), clock.expires_at_ms()?))
}
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Status {
    supported: bool,
}
pub(crate) fn status() -> Status {
    Status { supported: true }
}

use openless_core::dictation_references::ClipboardContent as Content;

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
    let own = writes().lock();
    if own.depth > 0 {
        return;
    }
    drop(own);
    if crate::insertion::owned_clipboard::is_own_offer() {
        s.filter.observe(revision, 0, 0, true);
        return;
    }
    let content = clipboard_content();
    // Ownership may have changed during a delayed clipboard render/read.
    let own = writes().lock();
    if own.depth > 0 || crate::insertion::clipboard_sequence() != Some(revision) {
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
            // Native contention already received short bounded retries. Do not
            // repeatedly decode the same malformed payload every 100ms.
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
        let platform_profile =
            crate::build_identity::platform_profile().with_capabilities(Default::default());
        let repositories =
            openless_core::BackendRepositories::open_with_profile(root, &platform_profile).unwrap();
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
        let root = std::env::temp_dir().join(format!("references-stop-{}", uuid::Uuid::new_v4()));
        let store = ReferenceStore::new(root.clone()).unwrap();
        let (backend, _preferences) = authorized_backend(&root.join("backend"));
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
        // The native recorder is still shutting down while another recording
        // starts and the user overwrites CLIPBOARD. Finish must not read it.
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
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn references_revocation_after_read_or_before_flush_never_commits_new_material() {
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
        assert!(!session.data.lock().dir.join("copy2.txt").exists());
        sessions().lock().remove(&id);
        drop(backend);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn references_failed_or_noop_write_guard_never_claims_a_user_revision() {
        let user_revision = 98765432101;
        {
            let _failed_lock_or_backup = self_write();
            // No successful write: no explicit revision commit.
        }
        assert!(!writes().lock().revisions.contains(&user_revision));
        let mut filter = ClipboardFilter::new(user_revision - 1);
        assert_eq!(
            filter.observe(
                user_revision,
                42,
                2,
                writes().lock().revisions.contains(&user_revision)
            ),
            FilterResult::Accept
        );
        let app_revision = user_revision + 1;
        let guard = self_write();
        guard.commit_revision(Some(app_revision));
        drop(guard);
        assert_eq!(
            filter.observe(
                app_revision,
                43,
                2,
                writes().lock().revisions.contains(&app_revision)
            ),
            FilterResult::SelfWrite
        );
        assert_eq!(
            filter.observe(app_revision + 1, 43, 2, false),
            FilterResult::Accept
        );
    }
    #[test]
    fn references_revoked_recording_never_flushes_a_new_clipboard_value() {
        let root =
            std::env::temp_dir().join(format!("references-revoked-{}", uuid::Uuid::new_v4()));
        let platform_profile =
            crate::build_identity::platform_profile().with_capabilities(Default::default());
        let repositories =
            openless_core::BackendRepositories::open_with_profile(&root, &platform_profile)
                .unwrap();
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
        assert!(!backend.get_preferences().dictation_references_enabled);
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
    fn reference_self_write_ownership_is_revision_not_text() {
        let own = OwnWrites {
            depth: 0,
            revisions: VecDeque::from([12]),
        };
        let mut filter = ClipboardFilter::new(10);
        assert_eq!(
            filter.observe(12, 42, 2, own.revisions.contains(&12)),
            FilterResult::SelfWrite
        );
        assert_eq!(
            filter.observe(13, 42, 2, own.revisions.contains(&13)),
            FilterResult::Accept
        );
    }
    #[test]
    fn references_host_clipboard_without_intent_images_files_limits_and_feedback() {
        let root = std::env::temp_dir().join(format!("references-host-{}", uuid::Uuid::new_v4()));
        let store = ReferenceStore::new(root.clone()).unwrap();
        let mut s = collection(store.begin("test", 0).unwrap());
        collect(&mut s, 10, Content::Text("baseline".into()));
        assert!(s.collector.references.is_empty());
        collect(&mut s, 11, Content::Text("menu copy".into()));
        collect(&mut s, 12, Content::Text("menu copy".into()));
        assert_eq!(s.collector.references.len(), 1);
        let image = include_bytes!("../../app/src-tauri/icons/32x32.png").to_vec();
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
}
