use openless_core::{
    dictation_references::ClipboardContent,
    text_delivery::{clipboard_delivery::revision_matches, lease::ClipboardSnapshot},
};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc, Arc, Mutex,
};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub(crate) struct Snapshot {
    pub revision: u64,
    pub own: bool,
    pub content: Option<ClipboardContent>,
    formats: Formats,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Formats {
    Empty,
    PlainText,
    Other,
}

impl Snapshot {
    fn empty(revision: u64) -> Self {
        Self {
            revision,
            own: false,
            content: None,
            formats: Formats::Empty,
        }
    }

    fn offer(
        revision: u64,
        own: bool,
        content: Option<ClipboardContent>,
        plain_only: bool,
    ) -> Self {
        Self {
            revision,
            own,
            content,
            formats: if plain_only {
                Formats::PlainText
            } else {
                Formats::Other
            },
        }
    }

    fn backup(self) -> Option<(ClipboardSnapshot, u64)> {
        let value = match self.content {
            Some(ClipboardContent::Text(text))
                if !self.own
                    && self.formats == Formats::PlainText
                    && text.len() <= openless_core::text_delivery::lease::MAX_BACKUP_BYTES =>
            {
                ClipboardSnapshot::Text(text)
            }
            None if self.formats == Formats::Empty => ClipboardSnapshot::Empty,
            _ => return None,
        };
        Some((value, self.revision))
    }

    fn backup_for_write(
        self,
        published: Option<&Receipt>,
        verified_bytes: impl FnOnce(&Receipt) -> Option<Arc<Vec<u8>>>,
    ) -> Option<(ClipboardSnapshot, u64)> {
        if !self.own {
            return self.backup();
        }
        // Clipboard managers can repeat our MIME marker. Only the live source
        // can supply the exact bytes paired with the last text receipt.
        let receipt = published.filter(|r| r.revision == self.revision)?;
        let bytes = verified_bytes(receipt)?;
        if bytes.len() > openless_core::text_delivery::lease::MAX_BACKUP_BYTES {
            return None;
        }
        let text = std::str::from_utf8(&bytes).ok()?.to_owned();
        Some((ClipboardSnapshot::Text(text), self.revision))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Receipt {
    pub revision: u64,
    pub token: String,
}
pub(crate) enum WriteGuard {
    Explicit,
    Revision(u64, Option<Arc<AtomicBool>>),
    Owned(Receipt),
}
enum Offer {
    Text(String),
    Image(&'static str, Vec<u8>),
}
enum Request {
    Read(mpsc::Sender<Option<Snapshot>>),
    Backup(Option<u64>, mpsc::Sender<Option<(ClipboardSnapshot, u64)>>),
    Publish(
        Offer,
        WriteGuard,
        mpsc::Sender<Result<Option<Receipt>, openless_core::BackendError>>,
    ),
    Clear(
        Receipt,
        mpsc::Sender<Result<bool, openless_core::BackendError>>,
    ),
    Owns(Receipt, mpsc::Sender<bool>),
}
struct Service {
    revision: Arc<AtomicU64>,
    tx: mpsc::Sender<Request>,
    live: Arc<AtomicBool>,
}
struct LiveLease(Arc<AtomicBool>);
impl Drop for LiveLease {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}
impl Service {
    fn supported(&self) -> bool {
        self.live.load(Ordering::Acquire)
    }
}
#[derive(Default)]
struct Recovery {
    current: Option<Arc<Service>>,
    retry_at: Option<Instant>,
}
impl Recovery {
    fn get(
        &mut self,
        now: Instant,
        connect: impl FnOnce() -> Option<Service>,
    ) -> Option<Arc<Service>> {
        if let Some(service) = self.current.as_ref().filter(|service| service.supported()) {
            return Some(service.clone());
        }
        self.current = None;
        if self.retry_at.is_some_and(|until| now < until) {
            return None;
        }
        self.retry_at = Some(now + Duration::from_secs(1));
        self.current = connect().map(Arc::new);
        self.current.clone()
    }
}
fn tagged(mut receipt: Receipt, generation: u64) -> Receipt {
    receipt.token = format!("g{generation}:{}", receipt.token);
    receipt
}
fn original(mut receipt: Receipt, generation: u64) -> Option<Receipt> {
    receipt.token = receipt
        .token
        .strip_prefix(&format!("g{generation}:"))?
        .to_owned();
    Some(receipt)
}
fn acknowledged(
    receipt: Option<Receipt>,
    generation: u64,
) -> Result<Option<Receipt>, openless_core::BackendError> {
    receipt.map(|receipt| Some(tagged(receipt,generation))).ok_or_else(|| openless_core::BackendError::new(
        openless_core::BackendErrorCode::OutcomeUnknown,"Clipboard write was dispatched but ownership was not verified; it was not replayed"))
}
fn start_service() -> Option<Service> {
    static GENERATION: AtomicU64 = AtomicU64::new(1);
    static REVISION: AtomicU64 = AtomicU64::new(1);
    let generation = GENERATION.fetch_add(1, Ordering::AcqRel);
    let (tx, rx) = mpsc::channel();
    let (ready, result) = mpsc::channel();
    let live = Arc::new(AtomicBool::new(false));
    let worker_live = live.clone();
    let revision = Arc::new(AtomicU64::new(0));
    let worker_revision = revision.clone();
    std::thread::Builder::new()
        .name("openless-clipboard".into())
        .spawn(move || {
            let _lease = LiveLease(worker_live.clone());
            #[cfg(target_os = "linux")]
            {
                let Some(mut native) = native::Clipboard::connect() else {
                    let _ = ready.send(false);
                    return;
                };
                let mut clock = RevisionClock {
                    raw: None,
                    stamp: worker_revision,
                };
                let mut published_text = None;
                while let Some(raw) = native.observed_revision() {
                    // Use the existing event pump, without asking the owner for data.
                    clock.observe(raw, &REVISION);
                    if !worker_live.load(Ordering::Relaxed) {
                        worker_live.store(true, Ordering::Release);
                        let _ = ready.send(true);
                    }
                    match rx.recv_timeout(Duration::from_millis(30)) {
                        Ok(Request::Read(reply)) => {
                            let _ = reply.send(native.read().map(|mut snapshot| {
                                snapshot.revision = clock.observe(snapshot.revision, &REVISION);
                                snapshot
                            }));
                        }
                        Ok(Request::Backup(expected, reply)) => {
                            // An already superseded recovery must not request the new owner's data.
                            if expected.is_some_and(|stamp| !clock.matches(stamp, native.observed_revision())) {
                                let _ = reply.send(None);
                                continue;
                            }
                            let value = native.read().and_then(|snapshot| {
                                snapshot.backup_for_write(published_text.as_ref(), |r| {
                                    native.text_bytes(r)
                                })
                            });
                            let _ =
                                reply.send(value.map(|(previous, raw)| {
                                    (previous, clock.observe(raw, &REVISION))
                                }));
                        }
                        Ok(Request::Publish(offer, guard, reply)) => {
                            let is_text = matches!(offer, Offer::Text(_));
                            let result = native.publish(offer, guard, generation, &clock);
                            match &result {
                                Ok(Some(receipt)) if is_text => {
                                    published_text = original(receipt.clone(), generation);
                                }
                                Ok(None) => {}
                                _ => published_text = None,
                            }
                            let _ = reply.send(result);
                        }
                        Ok(Request::Clear(expected, reply)) => {
                            let result = match original(expected, generation) {
                                Some(expected) => native
                                    .clear_if_owned(&expected)
                                    .then_some(true)
                                    .ok_or_else(unknown_clipboard),
                                _ => Ok(false),
                            };
                            let _ = reply.send(result);
                        }
                        Ok(Request::Owns(receipt, reply)) => {
                            let _ = reply.send(
                                original(receipt, generation)
                                    .is_some_and(|receipt| native.owns(&receipt)),
                            );
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                }
            }
            #[cfg(not(target_os = "linux"))]
            {
                let _ = (rx, ready.send(false), generation, worker_revision);
            }
        })
        .ok()?;
    result
        .recv_timeout(Duration::from_secs(2))
        .ok()
        .filter(|ok| *ok)
        .map(|_| Service { tx, live, revision })
}
#[derive(Default)]
struct RevisionClock {
    raw: Option<u64>,
    stamp: Arc<AtomicU64>,
}
impl RevisionClock {
    fn matches(&self, stamp: u64, raw: Option<u64>) -> bool {
        raw.is_some() && self.raw == raw && self.stamp.load(Ordering::Acquire) == stamp
    }

    fn observe(&mut self, raw: u64, sequence: &AtomicU64) -> u64 {
        if self.raw != Some(raw) {
            self.raw = Some(raw);
            self.stamp
                .store(sequence.fetch_add(1, Ordering::AcqRel), Ordering::Release);
        }
        self.stamp.load(Ordering::Acquire)
    }
}
#[derive(Clone, Default)]
pub struct LinuxClipboard {
    recovery: Arc<Mutex<Recovery>>,
    pub(crate) session: openless_core::text_delivery::clipboard_delivery::ClipboardSession,
}

#[derive(Clone)]
pub(crate) struct DictationClipboard {
    pub(crate) board: LinuxClipboard,
    pub(crate) expected: Option<u64>,
}

impl DictationClipboard {
    pub(crate) async fn recover_text(
        self,
        text: String,
        cancelled: Arc<AtomicBool>,
    ) -> Result<(), openless_core::BackendError> {
        tokio::task::spawn_blocking(move || {
            self.board.preserve(&text, self.expected, Some(cancelled)).map(drop)
        })
        .await
        .map_err(|_| {
            openless_core::BackendError::new(
                openless_core::BackendErrorCode::OutcomeUnknown,
                "clipboard recovery interrupted",
            )
        })?
    }
}

fn protected_clipboard() -> openless_core::BackendError {
    openless_core::BackendError::new(
        openless_core::BackendErrorCode::Platform,
        "insert_clipboard_protected",
    )
}

impl std::fmt::Debug for LinuxClipboard {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LinuxClipboard")
            .finish_non_exhaustive()
    }
}

impl LinuxClipboard {
    fn service(&self) -> Option<Arc<Service>> {
        self.recovery
            .lock()
            .unwrap()
            .get(Instant::now(), start_service)
    }

    // Never wait for connection setup or an in-flight clipboard read on the recording path.
    pub(crate) fn observed_revision(&self) -> Option<u64> {
        let recovery = self.recovery.try_lock().ok()?;
        if let Some(service) = recovery.current.as_ref().filter(|s| s.supported()) {
            return Some(service.revision.load(Ordering::Acquire));
        }
        // A new service may serve later sessions, never the one missing its baseline.
        if recovery.retry_at.is_none_or(|until| Instant::now() >= until) {
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                let clipboard = self.clone();
                runtime.spawn_blocking(move || clipboard.service());
            }
        }
        None
    }

    pub(crate) fn for_dictation(&self) -> DictationClipboard {
        DictationClipboard {
            board: self.clone(),
            expected: self.observed_revision(),
        }
    }

    pub(crate) fn supported(&self) -> bool {
        self.service().is_some_and(|service| service.supported())
    }
    pub(crate) fn snapshot(&self) -> Option<Snapshot> {
        self.request_read(Request::Read)
    }
    fn request_read<T>(
        &self,
        request: impl FnOnce(mpsc::Sender<Option<T>>) -> Request,
    ) -> Option<T> {
        let (tx, rx) = mpsc::channel();
        let service = self.service()?;
        if !service.live.load(Ordering::Acquire) {
            return None;
        }
        service.tx.send(request(tx)).ok()?;
        rx.recv_timeout(std::time::Duration::from_millis(500))
            .ok()
            .flatten()
    }

    pub(crate) fn backup(
        &self,
        expected: Option<u64>,
    ) -> Result<(ClipboardSnapshot, u64), openless_core::BackendError> {
        self.request_read(|reply| Request::Backup(expected, reply))
            .ok_or_else(protected_clipboard)
    }

    pub(crate) fn preserve(
        &self,
        text: &str,
        expected: Option<u64>,
        cancelled: Option<Arc<AtomicBool>>,
    ) -> Result<Receipt, openless_core::BackendError> {
        use openless_core::{BackendError, BackendErrorCode};
        let _delivery = self.session.lock();
        if text.is_empty() {
            return Err(BackendError::new(
                BackendErrorCode::Cancelled,
                "clipboard recovery cancelled",
            ));
        }
        check_recovery(cancelled.as_deref())?;
        let expected = expected.ok_or_else(protected_clipboard)?;
        let (_, revision) = self.backup(Some(expected))?;
        if !revision_matches(Some(expected), Some(revision)) {
            return Err(protected_clipboard());
        }
        self.write_text(text, WriteGuard::Revision(expected, cancelled))?
            .ok_or_else(protected_clipboard)
    }

    pub(crate) fn write_text(
        &self,
        text: &str,
        guard: WriteGuard,
    ) -> Result<Option<Receipt>, openless_core::BackendError> {
        self.write_offer(|reply| Request::Publish(Offer::Text(text.into()), guard, reply))
    }
    pub(crate) fn write_image(
        &self,
        path: &std::path::Path,
        guard: WriteGuard,
    ) -> Result<Option<Receipt>, openless_core::BackendError> {
        use std::io::Read;
        let unavailable = || {
            openless_core::BackendError::new(
                openless_core::BackendErrorCode::Unsupported,
                "Image file unavailable or too large",
            )
        };
        let file = std::fs::File::open(path).map_err(|_| unavailable())?;
        let mut bytes = Vec::new();
        if file
            .take(openless_core::dictation_references::MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .is_err()
            || bytes.len() as u64 > openless_core::dictation_references::MAX_BYTES
        {
            return Err(unavailable());
        }
        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let mime = match extension.as_str() {
            "jpg" | "jpeg" => "image/jpeg",
            "tif" | "tiff" => "image/tiff",
            _ => "image/png",
        };
        self.write_offer(|reply| Request::Publish(Offer::Image(mime, bytes), guard, reply))
    }

    pub(crate) fn restore_if_owned(
        &self,
        backup: ClipboardSnapshot,
        expected: &Receipt,
    ) -> Result<bool, openless_core::BackendError> {
        match backup {
            ClipboardSnapshot::Text(previous) => Ok(self
                .write_text(&previous, WriteGuard::Owned(expected.clone()))?
                .is_some()),
            ClipboardSnapshot::Empty => {
                self.write_offer(|reply| Request::Clear(expected.clone(), reply))
            }
            _ => Ok(false),
        }
    }
    fn write_offer<T: Default>(
        &self,
        request: impl FnOnce(mpsc::Sender<Result<T, openless_core::BackendError>>) -> Request,
    ) -> Result<T, openless_core::BackendError> {
        let Some(service) = self
            .service()
            .filter(|service| service.live.load(Ordering::Acquire))
        else {
            return Ok(T::default());
        };
        let (tx, rx) = mpsc::channel();
        if service.tx.send(request(tx)).is_err() {
            return Ok(T::default());
        }
        rx.recv_timeout(std::time::Duration::from_secs(1))
            .map_err(|_| unknown_clipboard())?
    }
    pub(crate) fn owns(&self, receipt: &Receipt) -> bool {
        let (tx, rx) = mpsc::channel();
        self.service().is_some_and(|service| {
            service.live.load(Ordering::Acquire)
                && service.tx.send(Request::Owns(receipt.clone(), tx)).is_ok()
                && rx
                    .recv_timeout(std::time::Duration::from_millis(500))
                    .unwrap_or(false)
        })
    }
}

fn check_recovery(cancelled: Option<&AtomicBool>) -> Result<(), openless_core::BackendError> {
    if crate::session_lifecycle::capture_blocked()
        || cancelled.is_some_and(|flag| flag.load(Ordering::Acquire)) {
        return Err(openless_core::BackendError::new(
            openless_core::BackendErrorCode::Cancelled, "clipboard recovery cancelled",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    #[test]
    fn unavailable_or_unsupported_data_can_never_be_treated_as_an_empty_selection() {
        assert_eq!(
            Snapshot::empty(7).backup(),
            Some((ClipboardSnapshot::Empty, 7))
        );
        assert_eq!(
            Snapshot::offer(8, false, Some(ClipboardContent::Text("a".into())), true).backup(),
            Some((ClipboardSnapshot::Text("a".into()), 8))
        );
        assert!(Snapshot::offer(8, false, None, false).backup().is_none());
        assert!(Snapshot::offer(
            8,
            false,
            Some(ClipboardContent::Text("html fallback".into())),
            false
        )
        .backup()
        .is_none());
        assert!(
            Snapshot::offer(9, true, Some(ClipboardContent::Text("owned".into())), true)
                .backup()
                .is_none()
        );
        assert!(Snapshot::offer(9, true, None, false).backup().is_none());
        assert!(
            Snapshot::offer(9, false, Some(ClipboardContent::TooLarge), false)
                .backup()
                .is_none()
        );
    }
    #[test]
    fn a_queued_recovery_observes_a_cancellation_before_publication() {
        let live = Arc::new(AtomicBool::new(false));
        check_recovery(Some(&live)).unwrap();
        let job = WriteGuard::Revision(7, Some(live.clone()));
        live.store(true, Ordering::Release);
        let WriteGuard::Revision(_, cancel) = job else { unreachable!() };
        assert_eq!(check_recovery(cancel.as_deref()).unwrap_err().code,
            openless_core::BackendErrorCode::Cancelled);
    }
    #[tokio::test]
    async fn a_missing_dictation_baseline_cannot_be_replaced_after_reconnection() {
        let clipboard = LinuxClipboard::default();
        let (tx, rx) = mpsc::channel();
        let pending = {
            let mut recovery = clipboard.recovery.lock().unwrap();
            let pending = clipboard.for_dictation();
            recovery.current = Some(Arc::new(Service {
                revision: Arc::new(AtomicU64::new(7)),
                live: Arc::new(AtomicBool::new(true)),
                tx,
            }));
            pending
        };
        assert_eq!(clipboard.for_dictation().expected, Some(7));
        let error = pending
            .recover_text("speech".into(), Arc::default())
            .await
            .unwrap_err();
        assert_eq!(error.message, "insert_clipboard_protected");
        assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
    }

    #[test]
    fn another_recovery_can_back_up_a_restored_or_manually_published_text() {
        for (revision, text) in [(8, "restored 📝"), (9, "recovered twice")] {
            let published = Receipt {
                revision,
                token: format!("offer-{revision}"),
            };
            let snapshot = || Snapshot::offer(revision, true, None, false);
            assert_eq!(
                snapshot().backup_for_write(Some(&published), |receipt| {
                    assert_eq!(receipt, &published);
                    Some(Arc::new(text.as_bytes().to_vec()))
                }),
                Some((ClipboardSnapshot::Text(text.into()), revision))
            );
            assert!(snapshot()
                .backup_for_write(None, |_| panic!("foreign marker"))
                .is_none());
            assert!(snapshot()
                .backup_for_write(Some(&published), |_| None)
                .is_none());
            assert!(Snapshot::offer(revision + 1, true, None, false)
                .backup_for_write(Some(&published), |_| panic!("stale owner"))
                .is_none());
        }
    }
    #[test]
    fn failed_initialization_and_dead_workers_are_recoverable_without_replaying_requests() {
        let mut recovery = Recovery::default();
        let now = Instant::now();
        assert!(recovery.get(now, || None).is_none());
        assert!(recovery
            .get(now, || panic!("retry must be throttled"))
            .is_none());
        let make = || {
            let (tx, _rx) = mpsc::channel();
            Some(Service {
                revision: Arc::default(),
                tx,
                live: Arc::new(AtomicBool::new(true)),
            })
        };
        let first = recovery.get(now + Duration::from_secs(1), make).unwrap();
        first.live.store(false, Ordering::Release);
        let second = recovery.get(now + Duration::from_secs(2), make).unwrap();
        assert!(!Arc::ptr_eq(&first, &second));
        let receipt = tagged(
            Receipt {
                revision: 1,
                token: "native-token".into(),
            },
            1,
        );
        assert!(original(receipt.clone(), 2).is_none());
        assert_eq!(original(receipt, 1).unwrap().token, "native-token");
        let sequence = AtomicU64::new(1);
        let mut old = RevisionClock::default();
        let mut new = RevisionClock::default();
        let prior = old.observe(1, &sequence);
        assert_eq!(old.observe(1, &sequence), prior);
        assert!(old.matches(prior, Some(1)));
        assert!(!old.matches(prior, Some(2)));
        assert!(!old.matches(prior, None));
        assert!(new.observe(1, &sequence) > prior);
        assert!(!new.matches(prior, Some(1)));
    }
    #[test]
    fn a_dispatched_clipboard_write_without_receipt_is_never_replayed() {
        assert_eq!(
            acknowledged(None, 1).unwrap_err().code,
            openless_core::BackendErrorCode::OutcomeUnknown
        );
        let receipt = acknowledged(
            Some(Receipt {
                revision: 3,
                token: "owned".into(),
            }),
            4,
        )
        .unwrap()
        .unwrap();
        assert!(original(receipt.clone(), 5).is_none());
        assert_eq!(original(receipt, 4).unwrap().revision, 3);
    }
    #[test]
    fn references_provider_finished_or_worker_disconnect_revokes_live_capability_even_with_a_channel(
    ) {
        let (tx, _rx) = mpsc::channel();
        let live = Arc::new(AtomicBool::new(true));
        let service = Service {
            revision: Arc::default(),
            tx,
            live: live.clone(),
        };
        assert!(service.supported());
        drop(LiveLease(live));
        assert!(!service.supported());
    }
}
fn unknown_clipboard() -> openless_core::BackendError {
    openless_core::BackendError::new(
        openless_core::BackendErrorCode::OutcomeUnknown,
        "Clipboard ownership could not be confirmed; inspect the clipboard before retrying",
    )
}

#[cfg(target_os = "linux")]
mod native {
    use super::*;
    mod wayland;
    mod ext_data;
    fn select_wayland<T>(
        ext: impl FnOnce() -> Option<T>,
        wlr: impl FnOnce() -> Option<T>,
    ) -> Option<T> {
        ext().or_else(wlr)
    }
    #[cfg(test)]
    #[test]
    fn ext_is_preferred_and_only_initialization_can_fall_back() {
        assert_eq!(
            select_wayland(|| Some("ext"), || panic!("must not bind another stack")),
            Some("ext")
        );
        assert_eq!(select_wayland(|| None, || Some("wlr")), Some("wlr"));
        assert_eq!(select_wayland::<()>(|| None, || None), None);
    }
    #[cfg(feature = "x11-clipboard")]
    mod x11;
    pub(super) enum Clipboard {
        Ext(Box<ext_data::Clipboard>),
        Wayland(Box<wayland::Clipboard>),
        #[cfg(feature = "x11-clipboard")]
        X11(Box<x11::Clipboard>),
    }
    impl Clipboard {
        pub fn connect() -> Option<Self> {
            if std::env::var_os("WAYLAND_DISPLAY").is_some() {
                return select_wayland(
                    || ext_data::Clipboard::connect().map(Box::new).map(Self::Ext),
                    || {
                        wayland::Clipboard::connect()
                            .map(Box::new)
                            .map(Self::Wayland)
                    },
                );
            }
            #[cfg(feature = "x11-clipboard")]
            {
                x11::Clipboard::connect().map(Box::new).map(Self::X11)
            }
            #[cfg(not(feature = "x11-clipboard"))]
            {
                None
            }
        }
        pub fn observed_revision(&mut self) -> Option<u64> {
            match self {
                Self::Ext(c) => c.observed_revision(),
                Self::Wayland(c) => c.observed_revision(),
                #[cfg(feature = "x11-clipboard")]
                Self::X11(c) => c.observed_revision(),
            }
        }
        pub fn read(&mut self) -> Option<Snapshot> {
            match self {
                Self::Ext(c) => c.read(),
                Self::Wayland(c) => c.read(),
                #[cfg(feature = "x11-clipboard")]
                Self::X11(c) => c.read(),
            }
        }
        pub fn revision(&mut self) -> Option<u64> {
            match self {
                Self::Ext(c) => c.revision(),
                Self::Wayland(c) => c.revision(),
                #[cfg(feature = "x11-clipboard")]
                Self::X11(c) => c.revision(),
            }
        }
        pub fn clear_if_owned(&mut self, expected: &Receipt) -> bool {
            match self {
                Self::Ext(c) => c.clear_if_owned(expected),
                Self::Wayland(c) => c.clear_if_owned(expected),
                #[cfg(feature = "x11-clipboard")]
                Self::X11(c) => c.clear_if_owned(expected),
            }
        }
        pub(super) fn publish(
            &mut self,
            offer: Offer,
            guard: WriteGuard,
            generation: u64,
            clock: &RevisionClock,
        ) -> Result<Option<Receipt>, openless_core::BackendError> {
            // X11 permits an atomic owner check and offer. Wayland only
            // provides an ordered roundtrip, so prepare all bytes first.
            #[cfg(feature = "x11-clipboard")]
            let _grab = match self {
                Self::X11(board) => Some(board.begin_change().ok_or_else(|| {
                    openless_core::BackendError::new(
                        openless_core::BackendErrorCode::Platform,
                        "X11 clipboard lock failed",
                    )
                })?),
                _ => None,
            };
            let current = match guard {
                WriteGuard::Explicit => true,
                WriteGuard::Revision(stamp, cancelled) => {
                    let current = clock.matches(stamp, self.revision());
                    check_recovery(cancelled.as_deref())?;
                    current
                }
                WriteGuard::Owned(receipt) => {
                    original(receipt, generation).is_some_and(|receipt| self.owns(&receipt))
                }
            };
            if !current {
                return Ok(None);
            }
            let receipt = match offer {
                Offer::Text(text) => match self {
                    Self::Ext(c) => c.write(text),
                    Self::Wayland(c) => c.write(text),
                    #[cfg(feature = "x11-clipboard")]
                    Self::X11(c) => c.write(text),
                },
                Offer::Image(mime, bytes) => match self {
                    Self::Ext(c) => c.write_bytes(mime, bytes),
                    Self::Wayland(c) => c.write_bytes(mime, bytes),
                    #[cfg(feature = "x11-clipboard")]
                    Self::X11(c) => c.write_bytes(mime, bytes),
                },
            };
            acknowledged(receipt, generation)
        }
        pub(super) fn text_bytes(&mut self, receipt: &Receipt) -> Option<Arc<Vec<u8>>> {
            if !self.owns(receipt) {
                return None;
            }
            match self {
                Self::Ext(c) => c.source_bytes(),
                Self::Wayland(c) => c.source_bytes(),
                #[cfg(feature = "x11-clipboard")]
                Self::X11(c) => Some(c.source_bytes()),
            }
        }
        pub fn owns(&mut self, receipt: &Receipt) -> bool {
            match self {
                Self::Ext(c) => c.owns(receipt),
                Self::Wayland(c) => c.owns(receipt),
                #[cfg(feature = "x11-clipboard")]
                Self::X11(c) => c.owns(receipt),
            }
        }
    }
    // Reading a text representation for references is safe, but publishing
    // it back would discard any accompanying HTML, files or private data.
    fn plain_text_only(types: &[String]) -> bool {
        !types.is_empty()
            && types.iter().all(|mime| {
                mime.eq_ignore_ascii_case("text/plain")
                    || mime.eq_ignore_ascii_case("text/plain;charset=utf-8")
                    || mime == "UTF8_STRING"
            })
    }

    pub(super) fn content(mime: &str, bytes: Vec<u8>) -> Option<ClipboardContent> {
        if bytes.len() as u64 > openless_core::dictation_references::MAX_BYTES {
            return Some(ClipboardContent::TooLarge);
        }
        match mime {
            "image/png" => return Some(ClipboardContent::Image(bytes, "png")),
            "image/jpeg" => return Some(ClipboardContent::Image(bytes, "jpg")),
            "image/tiff" => return Some(ClipboardContent::Image(bytes, "tiff")),
            _ => {}
        }
        let text = String::from_utf8(bytes).ok()?;
        if mime == "text/uri-list" {
            let paths = openless_core::dictation_references::clipboard_uri_paths(&text);
            return (!paths.is_empty()).then_some(ClipboardContent::Files(paths));
        }
        Some(ClipboardContent::Text(text))
    }
}
