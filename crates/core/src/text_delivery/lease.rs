use parking_lot::{Condvar, Mutex};
use std::{
    collections::VecDeque,
    fmt,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

/// Default protection window during which the target application may still be
/// asynchronously reading the pasted clipboard payload.
pub const DEFAULT_CONSUMPTION_WINDOW: Duration = Duration::from_millis(750);

/// Maximum backup payload size retained in memory for safe temporary restore.
pub const MAX_BACKUP_BYTES: usize = 16 * 1024 * 1024;

const LEDGER_CAPACITY: usize = 256;
const CONSUMPTION_POLL_SLICE: Duration = Duration::from_millis(35);
const EXIT_LOCK_WAIT: Duration = Duration::from_millis(500);
const EXIT_LOCK_STEP: Duration = Duration::from_millis(10);

/// All representations of one item in their native priority order. Never log payloads.
#[derive(Clone, PartialEq, Eq)]
pub struct ClipboardItem(pub Vec<(String, Vec<u8>)>);

impl fmt::Debug for ClipboardItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClipboardItem")
            .field("formats", &self.0.len())
            .finish_non_exhaustive()
    }
}

/// Typed snapshot of the clipboard captured before a temporary overwrite.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardSnapshot {
    /// Clipboard is genuinely empty (no items / no formats) and restores by clearing.
    Empty,
    /// Clipboard holds plain-text-compatible content that can be restored losslessly.
    Text(String),
    /// Shared by chained leases. Every item and format must be restorable.
    Items(Arc<[ClipboardItem]>),
    /// Unsupported, protected, promised or oversized content must remain untouched.
    NonText,
}

/// Intent of a clipboard write, used to control OS clipboard-history exclusion hints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteIntent {
    /// Explicit user copy or non-restored delivery: visible in OS clipboard history.
    Explicit,
    /// Temporary paste payload that will be restored afterwards: exclude from OS history.
    Transient,
    /// Restoring a prior clipboard snapshot: exclude from OS history.
    Restore,
}

/// Process-owned receipt identifying a verified clipboard write by board and OS revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteReceipt {
    pub revision: u64,
    pub board_id: usize,
}

/// Outcome of a native clipboard write or clear attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteOutcome {
    Written(WriteReceipt),
    CasMismatch,
}

/// Typed native clipboard failure, keeping transient unavailability distinct from empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardError {
    Protected,
    Unavailable(String),
    OwnershipLost,
    ClearedBeforeFailure(WriteReceipt),
    WriteFailed(String),
    TooLarge,
}

impl fmt::Display for ClipboardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Protected => f.write_str("clipboard content is protected"),
            Self::Unavailable(detail) => write!(f, "clipboard unavailable: {detail}"),
            Self::OwnershipLost => f.write_str("clipboard ownership changed"),
            Self::ClearedBeforeFailure(_) => f.write_str("clipboard write failed after clearing"),
            Self::WriteFailed(detail) => write!(f, "clipboard write failed: {detail}"),
            Self::TooLarge => f.write_str("clipboard payload too large"),
        }
    }
}

impl std::error::Error for ClipboardError {}

/// Process-local bounded ledger of OS clipboard revisions written by this process.
///
/// Ownership checks rely on the OS revision number plus this ledger rather than
/// requiring custom clipboard marker formats to survive clipboard managers.
pub struct OwnedRevisionLedger {
    entries: Mutex<VecDeque<(usize, u64)>>,
}

impl Default for OwnedRevisionLedger {
    fn default() -> Self {
        Self::new()
    }
}

impl OwnedRevisionLedger {
    pub const fn new() -> Self {
        Self {
            entries: Mutex::new(VecDeque::new()),
        }
    }

    pub fn record(&self, receipt: WriteReceipt) {
        let mut entries = self.entries.lock();
        let key = (receipt.board_id, receipt.revision);
        if entries.back() == Some(&key) {
            return;
        }
        entries.push_back(key);
        while entries.len() > LEDGER_CAPACITY {
            entries.pop_front();
        }
    }

    pub fn contains(&self, board_id: usize, revision: u64) -> bool {
        self.entries.lock().contains(&(board_id, revision))
    }

    pub fn owns(
        &self,
        receipt: &WriteReceipt,
        current_board_id: usize,
        current_revision: Option<u64>,
    ) -> bool {
        current_board_id == receipt.board_id
            && current_revision == Some(receipt.revision)
            && self.contains(receipt.board_id, receipt.revision)
    }
}

/// Compares clipboard text while treating Windows `\r\n` and `\n` line endings equivalently.
/// Bare `\r` without following `\n` remains distinct.
pub fn same_clipboard_text(expected: &str, actual: &str) -> bool {
    if expected == actual {
        return true;
    }
    let mut a = expected.as_bytes().iter().copied().peekable();
    let mut b = actual.as_bytes().iter().copied().peekable();
    fn next_normalized(
        iter: &mut std::iter::Peekable<std::iter::Copied<std::slice::Iter<'_, u8>>>,
    ) -> Option<u8> {
        let byte = iter.next()?;
        if byte == b'\r' && iter.peek() == Some(&b'\n') {
            return iter.next();
        }
        Some(byte)
    }
    loop {
        match (next_normalized(&mut a), next_normalized(&mut b)) {
            (Some(x), Some(y)) if x == y => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}

/// Deferred consumption protection and optional clipboard restore handed off after paste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeferredPasteLease {
    pub receipt_revision: u64,
    pub restore: Option<ClipboardSnapshot>,
    pub window: Duration,
}

/// Platform operations required by [`LeaseCoordinator`] to check ownership and restore.
pub trait LeaseBackend: Send + Sync + 'static {
    /// Lock-free query of the current clipboard revision.
    fn current_revision(&self) -> Option<u64>;

    /// Restores the complete snapshot only if the clipboard is still at `expected`.
    /// Returns `Ok(true)` if restored, `Ok(false)` on CAS mismatch, or `Err` on failure.
    fn restore_if_revision(
        &self,
        snapshot: &ClipboardSnapshot,
        expected: u64,
    ) -> Result<bool, String>;
}

struct ActiveLease {
    generation: u64,
    receipt_revision: u64,
    restore: Option<ClipboardSnapshot>,
    consume_until: Instant,
}

struct LeaseState {
    active: Option<ActiveLease>,
    next_generation: u64,
    worker_started: bool,
    shutting_down: bool,
    restoring: bool,
}

/// Coordinates deferred paste consumption windows and clipboard restoration without
/// holding the session delivery lock across the consumption wait.
///
/// Lock order invariant: whenever both locks are needed, always acquire
/// `ClipboardSession::lock()` (outer) BEFORE `LeaseCoordinator::state` (inner).
pub struct LeaseCoordinator {
    pub(super) delivery: Mutex<()>,
    backend: Arc<dyn LeaseBackend>,
    state: Mutex<LeaseState>,
    cv: Condvar,
    has_pending: AtomicBool,
    poll_slice: Duration,
}

impl LeaseCoordinator {
    pub fn new(backend: Arc<dyn LeaseBackend>) -> Arc<Self> {
        Self::with_poll_slice(backend, CONSUMPTION_POLL_SLICE)
    }

    pub fn with_poll_slice(backend: Arc<dyn LeaseBackend>, poll_slice: Duration) -> Arc<Self> {
        Arc::new(Self {
            delivery: Mutex::new(()),
            backend,
            state: Mutex::new(LeaseState {
                active: None,
                next_generation: 1,
                worker_started: false,
                shutting_down: false,
                restoring: false,
            }),
            cv: Condvar::new(),
            has_pending: AtomicBool::new(false),
            poll_slice: poll_slice.max(Duration::from_millis(1)),
        })
    }

    /// Registers a deferred paste lease. Must be called while holding `ClipboardSession::lock()`.
    pub fn register(self: &Arc<Self>, lease: DeferredPasteLease) -> bool {
        let mut state = self.state.lock();
        if state.shutting_down {
            return false;
        }
        let generation = state.next_generation;
        state.next_generation = state.next_generation.wrapping_add(1).max(1);
        state.active = Some(ActiveLease {
            generation,
            receipt_revision: lease.receipt_revision,
            restore: lease.restore,
            consume_until: Instant::now() + lease.window,
        });
        self.has_pending.store(true, Ordering::Release);
        if !state.worker_started {
            state.worker_started = true;
            let worker = Arc::clone(self);
            if std::thread::Builder::new()
                .name("openless-clipboard-lease".into())
                .spawn(move || worker.worker_loop())
                .is_err()
            {
                state.worker_started = false;
                state.active = None;
                self.has_pending.store(false, Ordering::Release);
                return false;
            }
        }
        self.cv.notify_all();
        true
    }

    /// Waits OUTSIDE `ClipboardSession::lock()` until any active paste lease's
    /// consumption window has elapsed or an external app has replaced the clipboard.
    pub fn wait_for_active_lease(&self) {
        if !self.has_pending.load(Ordering::Acquire) {
            return;
        }
        let mut state = self.state.lock();
        loop {
            let Some(active) = state.active.as_ref() else {
                self.has_pending.store(false, Ordering::Release);
                return;
            };
            let rev = active.receipt_revision;
            let until = active.consume_until;
            if self.backend.current_revision() != Some(rev) {
                state.active = None;
                self.has_pending.store(false, Ordering::Release);
                self.cv.notify_all();
                return;
            }
            let now = Instant::now();
            if now >= until {
                return;
            }
            self.cv
                .wait_for(&mut state, (until - now).min(self.poll_slice));
        }
    }

    /// Checks INSIDE `ClipboardSession::lock()` whether an active paste lease is
    /// still inside its consumption window.
    pub fn has_active_consuming_lease(&self) -> bool {
        if !self.has_pending.load(Ordering::Acquire) {
            return false;
        }
        let mut state = self.state.lock();
        let Some(active) = state.active.as_ref() else {
            self.has_pending.store(false, Ordering::Release);
            return false;
        };
        if self.backend.current_revision() != Some(active.receipt_revision) {
            state.active = None;
            self.has_pending.store(false, Ordering::Release);
            self.cv.notify_all();
            return false;
        }
        Instant::now() < active.consume_until
    }

    /// Inspects an expired pending restore so a chained temporary paste can inherit
    /// the true original clipboard snapshot instead of backing up the prior paste payload.
    /// Does NOT consume the lease yet (so if the new paste aborts before writing,
    /// the background worker still restores the original clipboard).
    pub fn inspect_inherited_backup(&self) -> Option<(ClipboardSnapshot, u64)> {
        if !self.has_pending.load(Ordering::Acquire) {
            return None;
        }
        let mut state = self.state.lock();
        let active = state.active.as_ref()?;
        let rev = active.receipt_revision;
        if self.backend.current_revision() != Some(rev) {
            state.active = None;
            self.has_pending.store(false, Ordering::Release);
            self.cv.notify_all();
            return None;
        }
        active.restore.clone().map(|snapshot| (snapshot, rev))
    }

    /// Cancels any active/expired lease after the clipboard has been intentionally overwritten.
    pub fn clear_lease(&self) {
        if !self.has_pending.load(Ordering::Acquire) {
            return;
        }
        let mut state = self.state.lock();
        if state.active.take().is_some() {
            self.has_pending.store(false, Ordering::Release);
            self.cv.notify_all();
        }
    }

    /// Settles an expired pending restore immediately (while holding `ClipboardSession::lock()`),
    /// unless the caller explicitly intends to CAS-replace `skip_if_revision`.
    pub fn settle_expired_restore_unless(&self, skip_if_revision: Option<u64>) {
        if !self.has_pending.load(Ordering::Acquire) {
            return;
        }
        let task = {
            let mut state = self.state.lock();
            let Some(active) = state.active.as_ref() else {
                self.has_pending.store(false, Ordering::Release);
                return;
            };
            let rev = active.receipt_revision;
            if self.backend.current_revision() != Some(rev) {
                state.active = None;
                self.has_pending.store(false, Ordering::Release);
                self.cv.notify_all();
                return;
            }
            if skip_if_revision == Some(rev) {
                return;
            }
            let active = state.active.take().unwrap();
            self.has_pending.store(false, Ordering::Release);
            self.cv.notify_all();
            active.restore.map(|snap| (snap, active.receipt_revision))
        };
        if let Some((snapshot, expected_rev)) = task {
            if self.backend.current_revision() == Some(expected_rev) {
                if let Err(error) = self.backend.restore_if_revision(&snapshot, expected_rev) {
                    log::warn!("[insertion] clipboard restore failed during settle: {error}");
                }
            }
        }
    }

    /// Waits out any remaining consumption window (bounded) and restores the original
    /// clipboard on process exit if our paste still owns it.
    pub fn flush_on_exit(&self) {
        if !self.has_pending.load(Ordering::Acquire) {
            let mut state = self.state.lock();
            state.shutting_down = true;
            self.cv.notify_all();
            return;
        }
        let deadline = Instant::now() + DEFAULT_CONSUMPTION_WINDOW;
        let needs_restore_or_drain = {
            let mut state = self.state.lock();
            while let Some(active) = state.active.as_ref() {
                if active.restore.is_none() {
                    state.active = None;
                    if !state.restoring {
                        self.has_pending.store(false, Ordering::Release);
                    }
                    break;
                }
                let rev = active.receipt_revision;
                if self.backend.current_revision() != Some(rev) {
                    state.active = None;
                    if !state.restoring {
                        self.has_pending.store(false, Ordering::Release);
                    }
                    break;
                }
                let target = active.consume_until.min(deadline);
                let now = Instant::now();
                if now >= target {
                    break;
                }
                self.cv
                    .wait_for(&mut state, (target - now).min(self.poll_slice));
            }
            let pending = state.restoring
                || state
                    .active
                    .as_ref()
                    .is_some_and(|active| active.restore.is_some());
            if !pending {
                state.shutting_down = true;
                self.cv.notify_all();
            }
            pending
        };
        if !needs_restore_or_drain {
            return;
        }
        let lock_deadline = Instant::now() + EXIT_LOCK_WAIT;
        let delivery = loop {
            if let Some(guard) = self.delivery.try_lock() {
                break Some(guard);
            }
            if Instant::now() >= lock_deadline {
                break None;
            }
            std::thread::sleep(EXIT_LOCK_STEP);
        };
        if let Some(_delivery) = delivery {
            let task = {
                let mut state = self.state.lock();
                state.shutting_down = true;
                let task = state.active.take().and_then(|active| {
                    active
                        .restore
                        .map(|snapshot| (snapshot, active.receipt_revision))
                });
                self.has_pending.store(false, Ordering::Release);
                self.cv.notify_all();
                task
            };
            if let Some((snapshot, expected_rev)) = task {
                if self.backend.current_revision() == Some(expected_rev) {
                    let _ = self.backend.restore_if_revision(&snapshot, expected_rev);
                }
            }
        } else {
            let mut state = self.state.lock();
            state.shutting_down = true;
            self.cv.notify_all();
        }
    }

    pub fn has_pending_lease(&self) -> bool {
        self.has_pending.load(Ordering::Acquire)
    }

    fn worker_loop(self: Arc<Self>) {
        loop {
            let generation = {
                let mut state = self.state.lock();
                loop {
                    if state.shutting_down {
                        return;
                    }
                    let Some(active) = state.active.as_ref() else {
                        self.cv.wait(&mut state);
                        continue;
                    };
                    let rev = active.receipt_revision;
                    let until = active.consume_until;
                    let generation = active.generation;
                    let has_restore = active.restore.is_some();

                    if self.backend.current_revision() != Some(rev) {
                        state.active = None;
                        self.has_pending.store(false, Ordering::Release);
                        self.cv.notify_all();
                        continue;
                    }

                    let now = Instant::now();
                    if now < until {
                        self.cv
                            .wait_for(&mut state, (until - now).min(self.poll_slice));
                        continue;
                    }

                    if !has_restore {
                        state.active = None;
                        self.has_pending.store(false, Ordering::Release);
                        self.cv.notify_all();
                        continue;
                    }

                    break generation;
                }
            };

            let _delivery = self.delivery.lock();
            let task = {
                let mut state = self.state.lock();
                match state.active.as_ref() {
                    Some(active) if active.generation == generation => {
                        let rev = active.receipt_revision;
                        let snapshot = active.restore.clone();
                        state.active = None;
                        state.restoring = snapshot.is_some();
                        if !state.restoring {
                            self.has_pending.store(false, Ordering::Release);
                        }
                        self.cv.notify_all();
                        snapshot.map(|snap| (snap, rev))
                    }
                    _ => None,
                }
            };
            if let Some((snapshot, expected_rev)) = task {
                if self.backend.current_revision() == Some(expected_rev) {
                    if let Err(error) = self.backend.restore_if_revision(&snapshot, expected_rev) {
                        log::warn!("[insertion] deferred clipboard restore failed: {error}");
                    }
                }
                let mut state = self.state.lock();
                state.restoring = false;
                if state.active.is_none() {
                    self.has_pending.store(false, Ordering::Release);
                }
                self.cv.notify_all();
            }
            drop(_delivery);
        }
    }
}
