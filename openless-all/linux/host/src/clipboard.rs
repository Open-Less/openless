use openless_core::dictation_references::ClipboardContent;
use std::sync::{mpsc, OnceLock, Arc, Mutex, atomic::{AtomicBool, AtomicU64, Ordering}};
use std::time::{Duration,Instant};

#[derive(Clone, Debug)]
pub(crate) struct Snapshot { pub revision: u64, pub own: bool, pub content: Option<ClipboardContent> }
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Receipt { pub revision: u64, pub token: String }
/// Never compare raw selection revisions across native worker restarts.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct RemoteRevision { generation: u64, raw: u64 }
type Authorization = Box<dyn FnOnce() -> bool + Send>;
enum Request {
    RemoteWrite(String, Authorization, mpsc::Sender<bool>),
    Remote(Option<RemoteRevision>, Authorization, mpsc::Sender<Option<(RemoteRevision, Option<String>)>>),
    Read(mpsc::Sender<Option<Snapshot>>),
    Write(String, mpsc::Sender<Result<Option<Receipt>, openless_core::BackendError>>),
    WriteIfOwned(String, Receipt, mpsc::Sender<Result<Option<Receipt>, openless_core::BackendError>>),
    Image(std::path::PathBuf, mpsc::Sender<Result<Option<Receipt>, openless_core::BackendError>>),
    Owns(Receipt, mpsc::Sender<bool>),
}
struct Service { tx: mpsc::Sender<Request>, live: Arc<AtomicBool> }
struct LiveLease(Arc<AtomicBool>);
impl Drop for LiveLease { fn drop(&mut self) { self.0.store(false, Ordering::Release); } }
impl Service { fn supported(&self) -> bool { self.live.load(Ordering::Acquire) } }
#[derive(Default)]
struct Recovery { current: Option<Arc<Service>>, retry_at: Option<Instant> }
impl Recovery {
    fn get(&mut self, now: Instant, connect: impl FnOnce() -> Option<Service>) -> Option<Arc<Service>> {
        if let Some(service) = self.current.as_ref().filter(|service| service.supported()) { return Some(service.clone()); }
        self.current = None;
        if self.retry_at.is_some_and(|until| now < until) { return None; }
        self.retry_at = Some(now + Duration::from_secs(1));
        self.current = connect().map(Arc::new);
        self.current.clone()
    }
}
fn tagged(mut receipt: Receipt, generation: u64) -> Receipt {
    receipt.token = format!("g{generation}:{}",receipt.token); receipt
}
fn original(mut receipt: Receipt, generation: u64) -> Option<Receipt> {
    receipt.token = receipt.token.strip_prefix(&format!("g{generation}:"))?.to_owned(); Some(receipt)
}
fn acknowledged(receipt: Option<Receipt>, generation: u64) -> Result<Option<Receipt>,openless_core::BackendError> {
    receipt.map(|receipt| Some(tagged(receipt,generation))).ok_or_else(|| openless_core::BackendError::new(
        openless_core::BackendErrorCode::OutcomeUnknown,"Clipboard write was dispatched but ownership was not verified; it was not replayed"))
}
fn start_service() -> Option<Service> {
    static GENERATION: AtomicU64 = AtomicU64::new(1);
    static REVISION: AtomicU64 = AtomicU64::new(1);
    let generation = GENERATION.fetch_add(1,Ordering::AcqRel);
    let (tx,rx) = mpsc::channel(); let (ready,result) = mpsc::channel();
    let live = Arc::new(AtomicBool::new(false)); let worker_live = live.clone();
    std::thread::Builder::new().name("openless-clipboard".into()).spawn(move || {
        let _lease = LiveLease(worker_live.clone());
        #[cfg(target_os="linux")]
        {
            let Some(mut native) = native::Clipboard::connect() else { let _ = ready.send(false); return; };
            worker_live.store(true,Ordering::Release); let _ = ready.send(true);
            let mut clock = RevisionClock::default();
            loop {
                if !native.pump() { break; }
                match rx.recv_timeout(Duration::from_millis(30)) {
                    Ok(Request::RemoteWrite(text, allowed, reply)) => {
                        let _ = reply.send(allowed() && native.write(text).is_some());
                    }
                    Ok(Request::Remote(previous, allowed, reply)) => {
                        // None means metadata only. A dead worker invalidates the grant's baseline.
                        let result = if !allowed() || previous.is_some_and(|p| p.generation != generation) { None } else {
                            native.remote_read(previous.map(|p| p.raw)).map(|snapshot| {
                                let revision = RemoteRevision { generation, raw: snapshot.revision };
                                let text = match snapshot.content {
                                    Some(ClipboardContent::Text(body)) if !snapshot.own => Some(body),
                                    _ => None,
                                };
                                (revision, text)
                            })
                        };
                        let _ = reply.send(result);
                    }
                    Ok(Request::Read(reply)) => { let _ = reply.send(native.read().map(|mut snapshot| {
                        snapshot.revision = clock.observe(snapshot.revision, &REVISION); snapshot
                    })); }
                    Ok(Request::Write(text,reply)) => { let _ = reply.send(acknowledged(native.write(text),generation)); }
                    Ok(Request::Image(path,reply)) => { let _ = reply.send(acknowledged(native.image(&path),generation)); }
                    Ok(Request::WriteIfOwned(text,expected,reply)) => {
                        let result = match original(expected,generation) {
                            None => Ok(None),
                            Some(expected) => native.write_if_owned(text, &expected).map(|receipt| {
                                receipt.map(|receipt| tagged(receipt, generation))
                            }),
                        };
                        let _ = reply.send(result);
                    }
                    Ok(Request::Owns(receipt,reply)) => { let _ = reply.send(original(receipt,generation).is_some_and(|receipt| native.owns(&receipt))); }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {},
                }
            }
        }
        #[cfg(not(target_os="linux"))]
        { let _ = (rx, ready.send(false), generation); }
    }).ok()?;
    result.recv_timeout(Duration::from_secs(2)).ok().filter(|ok| *ok).map(|_| Service { tx,live })
}
#[derive(Default)]
struct RevisionClock { raw: Option<u64>, stamp: u64 }
impl RevisionClock {
    fn observe(&mut self, raw: u64, sequence: &AtomicU64) -> u64 {
        if self.raw != Some(raw) { self.raw = Some(raw); self.stamp = sequence.fetch_add(1,Ordering::AcqRel); }
        self.stamp
    }
}
static SERVICE: OnceLock<Mutex<Recovery>> = OnceLock::new();
// OPENLESS_LINUX_BACKEND_CLIPBOARD may name `native` (see clipboard_fallback);
// this worker only ever connects the protocol stack it can actually open —
// Wayland `ext-data-control`/`wlr-data-control` when WAYLAND_DISPLAY is set,
// otherwise X11 — and never force-opens an inapplicable one.
// Settings must not start or recover a clipboard thread, or wait for creation.
pub(crate) fn passive_status() -> Option<bool> {
    let recovery = SERVICE.get()?.try_lock().ok()?;
    recovery.current.as_ref().map(|service| service.supported())
}
fn service() -> Option<Arc<Service>> {
    SERVICE.get_or_init(Default::default).lock().unwrap().get(Instant::now(),start_service)
}
pub(crate) fn supported() -> bool { service().is_some_and(|service| service.supported()) }
pub(crate) fn remote_write(text: String, allowed: impl FnOnce() -> bool + Send + 'static) -> bool {
    let (tx, rx) = mpsc::channel();
    service().is_some_and(|worker| worker.tx.send(Request::RemoteWrite(text, Box::new(allowed), tx)).is_ok()
        && rx.recv_timeout(Duration::from_secs(2)).unwrap_or(false))
}
pub(crate) fn remote_read(previous: Option<RemoteRevision>, allowed: impl FnOnce() -> bool + Send + 'static) -> Option<(RemoteRevision, Option<String>)> {
    let (tx, rx) = mpsc::channel();
    service()?.tx.send(Request::Remote(previous, Box::new(allowed), tx)).ok()?;
    rx.recv_timeout(Duration::from_secs(2)).ok()?
}
pub(crate) fn snapshot() -> Option<Snapshot> {
    let (tx, rx) = mpsc::channel();
    let service = service()?;
    if !service.live.load(Ordering::Acquire) { return None; }
    service.tx.send(Request::Read(tx)).ok()?;
    rx.recv_timeout(std::time::Duration::from_millis(500)).ok().flatten()
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    #[test]
    fn failed_initialization_and_dead_workers_are_recoverable_without_replaying_requests() {
        let mut recovery = Recovery::default(); let now = Instant::now();
        assert!(recovery.get(now,|| None).is_none());
        assert!(recovery.get(now,|| panic!("retry must be throttled")).is_none());
        let make = || { let (tx,_rx)=mpsc::channel(); Some(Service { tx,live:Arc::new(AtomicBool::new(true)) }) };
        let first = recovery.get(now+Duration::from_secs(1),make).unwrap();
        first.live.store(false,Ordering::Release);
        let second = recovery.get(now+Duration::from_secs(2),make).unwrap();
        assert!(!Arc::ptr_eq(&first,&second));
        let receipt = tagged(Receipt { revision:1,token:"native-token".into() },1);
        assert!(original(receipt.clone(),2).is_none());
        assert_eq!(original(receipt,1).unwrap().token,"native-token");
        let sequence = AtomicU64::new(1); let mut old = RevisionClock::default(); let mut new = RevisionClock::default();
        let prior = old.observe(1,&sequence); assert_eq!(old.observe(1,&sequence),prior);
        assert!(new.observe(1,&sequence)>prior);
    }
    #[test]
    fn stale_receipt_cannot_authorize_a_replacement_worker_with_identical_native_receipt() {
        let native = Receipt { revision: 7, token: "same-native-owner".into() };
        let stale = acknowledged(Some(native.clone()), 41).unwrap().unwrap();
        let current = acknowledged(Some(native), 42).unwrap().unwrap();
        assert!(original(stale.clone(), 42).is_none());
        assert!(original(current.clone(), 41).is_none());
        assert_eq!(original(stale, 41).unwrap().revision, 7);
        assert_eq!(original(current, 42).unwrap().revision, 7);
    }
    #[test]
    fn a_dispatched_clipboard_write_without_receipt_is_never_replayed() {
        assert_eq!(acknowledged(None,1).unwrap_err().code,openless_core::BackendErrorCode::OutcomeUnknown);
        let receipt = acknowledged(Some(Receipt { revision:3,token:"owned".into() }),4).unwrap().unwrap();
        assert!(original(receipt.clone(),5).is_none());
        assert_eq!(original(receipt,4).unwrap().revision,3);
    }
    #[test]
    fn references_provider_finished_or_worker_disconnect_revokes_live_capability_even_with_a_channel() {
        let (tx, _rx) = mpsc::channel();
        let live = Arc::new(AtomicBool::new(true));
        let service = Service { tx, live: live.clone() };
        assert!(service.supported());
        drop(LiveLease(live));
        assert!(!service.supported());
    }
}
pub(crate) fn write_text_receipt(text: &str) -> Result<Option<Receipt>, openless_core::BackendError> {
    write_offer(|reply| Request::Write(text.into(), reply))
}
pub(crate) fn write_image(path: &std::path::Path) -> Result<Option<Receipt>, openless_core::BackendError> {
    write_offer(|reply| Request::Image(path.into(), reply))
}
pub(crate) fn write_text_if_owned(text: &str, expected: &Receipt) -> Result<Option<Receipt>, openless_core::BackendError> {
    write_offer(|reply| Request::WriteIfOwned(text.into(), expected.clone(), reply))
}
fn write_offer(request: impl FnOnce(mpsc::Sender<Result<Option<Receipt>, openless_core::BackendError>>) -> Request) -> Result<Option<Receipt>, openless_core::BackendError> {
    let Some(service) = service().filter(|service| service.live.load(Ordering::Acquire)) else { return Ok(None); };
    let (tx, rx) = mpsc::channel();
    if service.tx.send(request(tx)).is_err() { return Ok(None); }
    rx.recv_timeout(std::time::Duration::from_secs(1)).map_err(|_| openless_core::BackendError::new(
        openless_core::BackendErrorCode::OutcomeUnknown,
        "Clipboard ownership could not be confirmed; inspect the clipboard before retrying",
    ))?
}
pub(crate) fn owns(receipt: &Receipt) -> bool {
    let (tx, rx) = mpsc::channel();
    service().is_some_and(|service| service.live.load(Ordering::Acquire)
        && service.tx.send(Request::Owns(receipt.clone(), tx)).is_ok()
        && rx.recv_timeout(std::time::Duration::from_millis(500)).unwrap_or(false))
}

#[cfg(target_os = "linux")]
mod native {
    use super::*;
    mod wayland;
    mod ext_data;
    fn select_wayland<T>(ext: impl FnOnce() -> Option<T>, wlr: impl FnOnce() -> Option<T>) -> Option<T> { ext().or_else(wlr) }
    #[cfg(test)]
    #[test]
    fn ext_is_preferred_and_only_initialization_can_fall_back() {
        assert_eq!(select_wayland(||Some("ext"),||panic!("must not bind another stack")),Some("ext"));
        assert_eq!(select_wayland(||None,||Some("wlr")),Some("wlr"));
        assert_eq!(select_wayland::<()>(||None,||None),None);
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
                return select_wayland(||ext_data::Clipboard::connect().map(Box::new).map(Self::Ext),
                    ||wayland::Clipboard::connect().map(Box::new).map(Self::Wayland));
            }
            #[cfg(feature = "x11-clipboard")]
            { x11::Clipboard::connect().map(Box::new).map(Self::X11) }
            #[cfg(not(feature = "x11-clipboard"))]
            { None }
        }
        pub fn pump(&mut self) -> bool { match self { Self::Ext(c) => c.pump(), Self::Wayland(c) => c.pump(), #[cfg(feature = "x11-clipboard")] Self::X11(c) => c.pump() } }
        pub fn remote_read(&mut self, previous: Option<u64>) -> Option<Snapshot> {
            match self {
                Self::Ext(c) => c.read_mode(Some(previous)),
                Self::Wayland(c) => c.read_mode(Some(previous)),
                #[cfg(feature = "x11-clipboard")]
                Self::X11(c) => c.read_mode(Some(previous)),
            }
        }
        pub fn read(&mut self) -> Option<Snapshot> { match self { Self::Ext(c) => c.read(), Self::Wayland(c) => c.read(), #[cfg(feature = "x11-clipboard")] Self::X11(c) => c.read() } }
        pub fn write(&mut self, text: String) -> Option<Receipt> { match self { Self::Ext(c) => c.write(text), Self::Wayland(c) => c.write(text), #[cfg(feature = "x11-clipboard")] Self::X11(c) => c.write(text) } }
        pub fn write_if_owned(&mut self, text: String, expected: &Receipt) -> Result<Option<Receipt>, openless_core::BackendError> {
            match self {
                Self::Ext(_) | Self::Wayland(_) => Err(openless_core::BackendError::new(
                    openless_core::BackendErrorCode::Unsupported,
                    "Conditional clipboard replacement is unavailable on this Wayland protocol",
                )),
                #[cfg(feature = "x11-clipboard")]
                Self::X11(c) => c.write_if_owned(text, expected).map(Some).ok_or_else(|| {
                    openless_core::BackendError::new(
                        openless_core::BackendErrorCode::OutcomeUnknown,
                        "Conditional clipboard replacement was dispatched but could not be verified",
                    )
                }),
            }
        }
        pub fn owns(&mut self, receipt: &Receipt) -> bool { match self { Self::Ext(c) => c.owns(receipt), Self::Wayland(c) => c.owns(receipt), #[cfg(feature = "x11-clipboard")] Self::X11(c) => c.owns(receipt) } }
        pub fn image(&mut self, path: &std::path::Path) -> Option<Receipt> {
            use std::io::Read;
            let Ok(file) = std::fs::File::open(path) else { return None; };
            let mut bytes = Vec::new();
            if file.take(openless_core::dictation_references::MAX_BYTES + 1).read_to_end(&mut bytes).is_err()
                || bytes.len() as u64 > openless_core::dictation_references::MAX_BYTES { return None; }
            let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
            let mime = match extension.as_str() { "jpg" | "jpeg" => "image/jpeg", "tif" | "tiff" => "image/tiff", _ => "image/png" };
            match self { Self::Ext(c) => c.write_bytes(mime, bytes), Self::Wayland(c) => c.write_bytes(mime, bytes), #[cfg(feature = "x11-clipboard")] Self::X11(c) => c.write_bytes(mime, bytes) }
        }
    }
    // Restrict remote export to ordinary text offers. Unknown metadata may be
    // a password manager hint (e.g. x-kde-passwordManagerHint or x-kde-onlyReplaceEmpty).
    fn remote_metadata_only(remote: Option<Option<u64>>, revision: u64) -> bool {
        remote.is_some_and(|previous| previous.is_none() || previous == Some(revision))
    }
    #[test]
    fn remote_clipboard_never_requests_old_or_sensitive_offers() {
        assert!(remote_metadata_only(Some(None), 10));
        assert!(remote_metadata_only(Some(Some(10)), 10));
        assert!(!remote_metadata_only(Some(Some(10)), 11));
        assert!(remote_format("text/plain;charset=utf-8"));
        for hint in ["x-kde-passwordManagerHint", "application/x-openless-clipboard", "x-sensitive", "text/uri-list", "image/png"] {
            assert!(!remote_format(hint));
        }
    }
    fn remote_format(mime: &str) -> bool {
        matches!(mime.to_ascii_lowercase().as_str(), "text/plain" | "text/plain;charset=utf-8"
            | "text/plain;charset=utf8" | "utf8_string" | "string" | "text" | "compound_text"
            | "targets" | "timestamp" | "multiple" | "save_targets" | "text/html" | "text/rtf")
    }
    pub(super) fn content(mime: &str, bytes: Vec<u8>) -> Option<ClipboardContent> {
        if bytes.len() as u64 > openless_core::dictation_references::MAX_BYTES { return Some(ClipboardContent::TooLarge); }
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
