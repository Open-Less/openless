#[derive(Debug, thiserror::Error)]
pub enum TypeError {
    #[allow(dead_code)]
    #[error("{source} after {typed_chars} chars were sent")]
    Partial {
        typed_chars: usize,
        #[source]
        source: Box<TypeError>,
    },

    #[error("CGEventSourceCreate returned null")]
    SourceAllocFailed,

    #[error("CGEventCreateKeyboardEvent returned null")]
    EventAllocFailed,

    #[error("Secure Event Input is enabled — synthetic keystrokes will be silently dropped")]
    SecureInputActive,

    #[error("streaming keyboard insertion was cancelled")]
    Cancelled,
}

impl TypeError {
    pub fn typed_chars(&self) -> usize {
        match self {
            TypeError::Partial { typed_chars, .. } => *typed_chars,
            _ => 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TisError {
    #[error("dispatch to main thread failed: {0}")]
    MainThreadDispatch(String),
    #[error("current keyboard input source is unavailable")]
    CurrentSourceUnavailable,
    #[error("no selectable ASCII-capable keyboard input source is installed")]
    AsciiSourceNotFound,
    #[error("TISSelectInputSource failed: OSStatus={0}")]
    SelectFailed(i32),
    #[error("input source acquisition was cancelled")]
    Cancelled,
    #[error("input source acquisition was superseded by a newer session")]
    Superseded,
    #[error("another input source lease is already active")]
    Busy,
}

mod macos_impl {
    use super::{TisError, TypeError};
    use crate::desktop_host::AppHandle;
    use crate::types::MacosNewlineMode;
    use std::ffi::{c_char, c_void};
    use std::ptr::NonNull;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, OnceLock};
    use std::time::Duration;

    const INTER_KEYSTROKE_DELAY: Duration = Duration::from_millis(1);

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum MacKeystroke {
        ShiftReturn,
        LineFeed,
        Return,
        Swallow,
        Unicode,
    }

    pub(super) fn classify_mac_keystroke(ch: char, mode: MacosNewlineMode) -> MacKeystroke {
        match ch {
            '\n' => match mode {
                MacosNewlineMode::Auto => MacKeystroke::ShiftReturn,
                MacosNewlineMode::ShiftReturn => MacKeystroke::ShiftReturn,
                MacosNewlineMode::LineFeed => MacKeystroke::LineFeed,
                MacosNewlineMode::Return => MacKeystroke::Return,
            },
            '\r' => MacKeystroke::Swallow,
            _ => MacKeystroke::Unicode,
        }
    }

    /// Owned CoreFoundation `TISInputSourceRef` (+1 retain count).
    ///
    /// # Safety
    /// - Always holds a non-null `TISInputSourceRef` from a Copy/Create/Retain API.
    /// - All Carbon TIS queries and `TISSelectInputSource` calls execute exclusively on the macOS
    ///   main thread per `HIToolbox/TextInputSources.h`.
    /// - Normal drops run on the main thread when the lease restores or rolls back; `Drop` calls
    ///   `CFRelease` (thread-safe for refcount management in CoreFoundation) as an RAII safety net
    ///   so handles never leak even if main-thread dispatch fails or unwinds.
    struct OwnedTisSource(NonNull<c_void>);

    // SAFETY: `TISInputSourceRef` is an opaque process-local CF object. All TIS API calls on it
    // are strictly marshalled to the main thread; moving ownership between threads only transfers
    // the handle until main-thread use or `CFRelease` in `Drop`.
    unsafe impl Send for OwnedTisSource {}

    impl OwnedTisSource {
        fn from_raw(raw: TISInputSourceRef) -> Option<Self> {
            NonNull::new(raw).map(Self)
        }

        fn as_raw(&self) -> TISInputSourceRef {
            self.0.as_ptr()
        }
    }

    impl Drop for OwnedTisSource {
        fn drop(&mut self) {
            // SAFETY: `self.0` is a valid non-null `TISInputSourceRef` owned with a +1 retain count.
            unsafe { CFRelease(self.0.as_ptr().cast_const()) };
        }
    }

    pub(crate) fn post_keystroke(chunk: &str, kind: MacKeystroke) -> Result<(), TypeError> {
        if is_secure_input_enabled() {
            return Err(TypeError::SecureInputActive);
        }
        match kind {
            MacKeystroke::ShiftReturn => send_shift_return(),
            MacKeystroke::LineFeed => send_line_feed(),
            MacKeystroke::Return => send_return(),
            MacKeystroke::Swallow => Ok(()),
            MacKeystroke::Unicode => send_unicode_text(chunk),
        }
    }

    #[cfg(test)]
    pub(super) fn type_unicode_chunk_with_sender(
        text: &str,
        newline_mode: MacosNewlineMode,
        send: impl FnMut(&str, MacKeystroke) -> Result<(), TypeError>,
    ) -> Result<usize, TypeError> {
        type_unicode_chunk_with_sender_and_cancel(text, newline_mode, || false, send)
    }

    pub(crate) fn type_unicode_chunk_with_sender_and_cancel(
        text: &str,
        newline_mode: MacosNewlineMode,
        mut should_cancel: impl FnMut() -> bool,
        mut send: impl FnMut(&str, MacKeystroke) -> Result<(), TypeError>,
    ) -> Result<usize, TypeError> {
        let mut typed_chars = 0;
        let mut remaining = text;
        while let Some(ch) = remaining.chars().next() {
            if should_cancel() {
                return Err(partial_or_original(typed_chars, TypeError::Cancelled));
            }
            let kind = classify_mac_keystroke(ch, newline_mode);
            let mut end = ch.len_utf8();
            if kind == MacKeystroke::Unicode {
                end = unicode_event_end(remaining);
            }
            let chunk = &remaining[..end];
            if let Err(e) = send(chunk, kind) {
                return Err(partial_or_original(typed_chars, e));
            }
            typed_chars += chunk.chars().count();
            remaining = &remaining[end..];
            if should_cancel() {
                if remaining.is_empty() {
                    break;
                }
                return Err(partial_or_original(typed_chars, TypeError::Cancelled));
            }
            std::thread::sleep(if chunk == " " {
                Duration::from_millis(25)
            } else {
                INTER_KEYSTROKE_DELAY
            });
        }
        Ok(typed_chars)
    }

    const MAX_UNICODE_EVENT_UNITS: usize = 20;

    pub(super) fn unicode_event_end(remaining: &str) -> usize {
        let mut units = 0;
        let mut end = 0;
        let mut previous = 0;
        for ch in remaining.chars() {
            if matches!(ch, '\r' | '\n') || units + ch.len_utf16() > MAX_UNICODE_EVENT_UNITS {
                break;
            }
            previous = end;
            units += ch.len_utf16();
            end += ch.len_utf8();
        }
        // Keep a lone trailing space with its preceding scalar.
        if let Some(rest) = remaining[end..].strip_prefix(' ') {
            if rest.is_empty() || rest.starts_with(['\r', '\n']) {
                return previous;
            }
        }
        end
    }

    fn partial_or_original(typed_chars: usize, source: TypeError) -> TypeError {
        if typed_chars == 0 {
            source
        } else {
            TypeError::Partial {
                typed_chars,
                source: Box::new(source),
            }
        }
    }

    fn send_unicode_text(text: &str) -> Result<(), TypeError> {
        let mut buf = [0u16; MAX_UNICODE_EVENT_UNITS];
        let mut len = 0;
        for unit in text.encode_utf16() {
            buf[len] = unit;
            len += 1;
        }
        post_key_event(0, 0, Some(&buf[..len]))
    }

    fn send_shift_return() -> Result<(), TypeError> {
        post_key_event(KEY_RETURN, KCG_EVENT_FLAG_MASK_SHIFT, None)
    }

    fn send_line_feed() -> Result<(), TypeError> {
        send_unicode_text("\n")
    }

    fn send_return() -> Result<(), TypeError> {
        post_key_event(KEY_RETURN, 0, None)
    }

    fn post_key_event(
        virtual_key: CgKeyCode,
        flags: CgEventFlags,
        unicode: Option<&[u16]>,
    ) -> Result<(), TypeError> {
        unsafe {
            let src = CGEventSourceCreate(KCG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE);
            if src.is_null() {
                return Err(TypeError::SourceAllocFailed);
            }
            let down = CGEventCreateKeyboardEvent(src, virtual_key, true);
            let up = CGEventCreateKeyboardEvent(src, virtual_key, false);
            if down.is_null() || up.is_null() {
                if !down.is_null() {
                    CFRelease(down as _);
                }
                if !up.is_null() {
                    CFRelease(up as _);
                }
                CFRelease(src as _);
                return Err(TypeError::EventAllocFailed);
            }
            CGEventSetFlags(down, flags);
            CGEventSetFlags(up, flags);
            if let Some(utf16) = unicode {
                CGEventKeyboardSetUnicodeString(down, utf16.len(), utf16.as_ptr());
                CGEventKeyboardSetUnicodeString(up, utf16.len(), utf16.as_ptr());
            }
            CGEventPost(KCG_HID_EVENT_TAP, down);
            CGEventPost(KCG_HID_EVENT_TAP, up);
            CFRelease(down as _);
            CFRelease(up as _);
            CFRelease(src as _);
        }
        Ok(())
    }

    pub fn is_secure_input_enabled() -> bool {
        unsafe { IsSecureEventInputEnabled() != 0 }
    }

    type MainWork = Box<dyn FnOnce() + Send + 'static>;

    /// Minimal seam for TIS operations on the macOS main thread.
    /// Production uses Carbon `TextInputSources`; unit tests inject an in-memory driver.
    pub(super) trait TisDriver: Send + Sync + 'static {
        type Source: Send + 'static;

        /// Schedules `work` onto the main thread.
        fn dispatch_main(&self, work: MainWork) -> Result<(), String>;

        /// Must only be called inside `dispatch_main`.
        fn current_source(&self) -> Option<Self::Source>;

        /// Must only be called inside `dispatch_main`.
        fn is_ascii_capable(&self, source: &Self::Source) -> bool;

        /// Must only be called inside `dispatch_main`.
        fn sources_match(&self, a: &Self::Source, b: &Self::Source) -> bool;

        /// Selects an enabled, selectable ASCII-capable keyboard input source.
        /// Must only be called inside `dispatch_main`.
        fn select_ascii_source(&self) -> Result<Self::Source, TisError>;

        /// Selects a previously captured keyboard input source.
        /// Must only be called inside `dispatch_main`.
        fn select_source(&self, source: &Self::Source) -> Result<(), TisError>;
    }

    struct CoordinatorState {
        latest_issued_id: u64,
        active_owner: Option<u64>,
    }

    pub(super) struct LeaseCoordinator {
        state: parking_lot::Mutex<CoordinatorState>,
    }

    struct ActiveOwnerGuard<'a> {
        id: u64,
        coordinator: &'a LeaseCoordinator,
        armed: bool,
    }

    impl Drop for ActiveOwnerGuard<'_> {
        fn drop(&mut self) {
            if self.armed {
                self.coordinator.release_if_owner(self.id);
            }
        }
    }

    impl LeaseCoordinator {
        pub(super) fn new() -> Self {
            Self {
                state: parking_lot::Mutex::new(CoordinatorState {
                    latest_issued_id: 0,
                    active_owner: None,
                }),
            }
        }

        fn issue(&self) -> u64 {
            let mut state = self.state.lock();
            state.latest_issued_id += 1;
            state.latest_issued_id
        }

        fn begin_main_acquire(&self, id: u64) -> Result<ActiveOwnerGuard<'_>, TisError> {
            let mut state = self.state.lock();
            // Never displace an active owner: it alone holds the restore responsibility.
            if state.active_owner.is_some() {
                return Err(TisError::Busy);
            }
            if state.latest_issued_id != id {
                return Err(TisError::Superseded);
            }
            state.active_owner = Some(id);
            Ok(ActiveOwnerGuard {
                id,
                coordinator: self,
                armed: true,
            })
        }

        fn is_owner(&self, id: u64) -> bool {
            self.state.lock().active_owner == Some(id)
        }

        fn release_if_owner(&self, id: u64) {
            let mut state = self.state.lock();
            if state.active_owner == Some(id) {
                state.active_owner = None;
            }
        }
    }

    fn system_coordinator() -> Arc<LeaseCoordinator> {
        static COORDINATOR: OnceLock<Arc<LeaseCoordinator>> = OnceLock::new();
        Arc::clone(COORDINATOR.get_or_init(|| Arc::new(LeaseCoordinator::new())))
    }

    struct SwitchRecord<S> {
        previous: S,
        selected: S,
    }

    struct AcquireCancelGuard {
        cancelled: Arc<AtomicBool>,
        armed: bool,
    }

    impl Drop for AcquireCancelGuard {
        fn drop(&mut self) {
            if self.armed {
                self.cancelled.store(true, Ordering::Release);
            }
        }
    }

    pub(super) struct ManagedLease<D: TisDriver> {
        id: u64,
        coordinator: Arc<LeaseCoordinator>,
        driver: Arc<D>,
        /// `Some` only while this lease owns an unrestored `previous -> selected` switch.
        slot: parking_lot::Mutex<Option<SwitchRecord<D::Source>>>,
        #[cfg(test)]
        switched: bool,
    }

    impl<D: TisDriver> ManagedLease<D> {
        fn new(
            id: u64,
            coordinator: Arc<LeaseCoordinator>,
            driver: Arc<D>,
            record: Option<SwitchRecord<D::Source>>,
        ) -> Self {
            #[cfg(test)]
            let switched = record.is_some();
            Self {
                id,
                coordinator,
                driver,
                slot: parking_lot::Mutex::new(record),
                #[cfg(test)]
                switched,
            }
        }

        #[cfg(test)]
        pub(super) fn did_switch(&self) -> bool {
            self.switched
        }

        pub(super) async fn restore(&self) -> Result<(), TisError> {
            let Some(record) = self.slot.lock().take() else {
                return Ok(());
            };
            let id = self.id;
            let coordinator = Arc::clone(&self.coordinator);
            let driver = Arc::clone(&self.driver);
            let (tx, rx) = tokio::sync::oneshot::channel();
            if let Err(err) = self.driver.dispatch_main(Box::new(move || {
                let result =
                    execute_guarded_restore_on_main(id, &coordinator, driver.as_ref(), record);
                let _ = tx.send(result);
            })) {
                self.coordinator.release_if_owner(id);
                return Err(TisError::MainThreadDispatch(err));
            }
            rx.await.map_err(|e| {
                self.coordinator.release_if_owner(id);
                TisError::MainThreadDispatch(e.to_string())
            })?
        }

        fn restore_inline_on_main(&self) {
            let Some(record) = self.slot.lock().take() else {
                return;
            };
            if let Err(error) = execute_guarded_restore_on_main(
                self.id,
                &self.coordinator,
                self.driver.as_ref(),
                record,
            ) {
                log::warn!(
                    "[unicode-keystroke] inline rollback after cancelled acquisition failed: {error}"
                );
            }
        }
    }

    impl<D: TisDriver> Drop for ManagedLease<D> {
        fn drop(&mut self) {
            let Some(record) = self.slot.get_mut().take() else {
                return;
            };
            let id = self.id;
            let coordinator = Arc::clone(&self.coordinator);
            let driver = Arc::clone(&self.driver);
            if let Err(error) = self.driver.dispatch_main(Box::new(move || {
                if let Err(restore_error) =
                    execute_guarded_restore_on_main(id, &coordinator, driver.as_ref(), record)
                {
                    log::warn!(
                        "[unicode-keystroke] deferred input source restore on lease drop failed: {restore_error}"
                    );
                }
            })) {
                self.coordinator.release_if_owner(id);
                log::warn!(
                    "[unicode-keystroke] failed to dispatch input source restore on lease drop: {error}"
                );
            }
        }
    }

    fn execute_guarded_restore_on_main<D: TisDriver>(
        id: u64,
        coordinator: &LeaseCoordinator,
        driver: &D,
        record: SwitchRecord<D::Source>,
    ) -> Result<(), TisError> {
        // Only the active owner may restore; hold ownership until this finishes so re-entrant
        // acquires cannot switch TIS mid-restore.
        if !coordinator.is_owner(id) {
            log::debug!(
                "[unicode-keystroke] skipping input source restore: lease {id} is not the active owner"
            );
            return Ok(());
        }
        let _owner_guard = ActiveOwnerGuard {
            id,
            coordinator,
            armed: true,
        };
        // Restore only if the current input source is still the one this lease selected.
        // User manual input source changes always take precedence.
        let Some(current) = driver.current_source() else {
            log::debug!(
                "[unicode-keystroke] skipping input source restore: current input source unavailable"
            );
            return Ok(());
        };
        if !driver.sources_match(&current, &record.selected) {
            log::debug!(
                "[unicode-keystroke] skipping input source restore: user changed input source"
            );
            return Ok(());
        }
        // `current` and `record` (`previous`, `selected`) drop on the main thread when this returns.
        driver.select_source(&record.previous)
    }

    pub(super) async fn acquire_with_driver<D: TisDriver>(
        driver: Arc<D>,
        coordinator: Arc<LeaseCoordinator>,
    ) -> Result<ManagedLease<D>, TisError> {
        let id = coordinator.issue();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        // Declared after `rx` so on future drop `cancel_guard` marks `cancelled` before `rx`
        // closes. If a lease was already buffered in `rx`, dropping `rx` triggers
        // `ManagedLease::drop`, which dispatches guarded restore onto the main thread.
        let mut cancel_guard = AcquireCancelGuard {
            cancelled: Arc::clone(&cancelled),
            armed: true,
        };

        let task_driver = Arc::clone(&driver);
        let task_coordinator = Arc::clone(&coordinator);
        let task_cancelled = Arc::clone(&cancelled);
        if let Err(err) = driver.dispatch_main(Box::new(move || {
            let result = acquire_on_main(id, &task_coordinator, &task_driver, &task_cancelled);
            if let Err(Ok(lease)) = tx.send(result) {
                lease.restore_inline_on_main();
            }
        })) {
            cancel_guard.armed = false;
            return Err(TisError::MainThreadDispatch(err));
        }

        let result = rx
            .await
            .map_err(|e| TisError::MainThreadDispatch(e.to_string()))?;
        cancel_guard.armed = false;
        result
    }

    fn acquire_on_main<D: TisDriver>(
        id: u64,
        coordinator: &Arc<LeaseCoordinator>,
        driver: &Arc<D>,
        cancelled: &AtomicBool,
    ) -> Result<ManagedLease<D>, TisError> {
        if cancelled.load(Ordering::Acquire) {
            return Err(TisError::Cancelled);
        }
        let mut owner_guard = coordinator.begin_main_acquire(id)?;

        let Some(current) = driver.current_source() else {
            return Err(TisError::CurrentSourceUnavailable);
        };

        // Already ASCII-capable (e.g. Dvorak, US, ABC, German, Japanese Romaji):
        // do not switch or hold ownership; `owner_guard` releases on return.
        if driver.is_ascii_capable(&current) {
            if cancelled.load(Ordering::Acquire) {
                return Err(TisError::Cancelled);
            }
            return Ok(ManagedLease::new(
                id,
                Arc::clone(coordinator),
                Arc::clone(driver),
                None,
            ));
        }

        let selected = driver.select_ascii_source()?;

        if driver.sources_match(&current, &selected) {
            if cancelled.load(Ordering::Acquire) {
                return Err(TisError::Cancelled);
            }
            return Ok(ManagedLease::new(
                id,
                Arc::clone(coordinator),
                Arc::clone(driver),
                None,
            ));
        }

        // Re-check cancellation after switching. If aborted mid-switch, roll back immediately
        // on the main thread (only if current is still what we selected) while still holding
        // ownership via `owner_guard`.
        if cancelled.load(Ordering::Acquire) {
            if let Some(now) = driver.current_source() {
                if driver.sources_match(&now, &selected) {
                    if let Err(error) = driver.select_source(&current) {
                        log::warn!(
                            "[unicode-keystroke] inline rollback after aborted switch failed: {error}"
                        );
                    }
                }
            }
            return Err(TisError::Cancelled);
        }

        owner_guard.armed = false;
        Ok(ManagedLease::new(
            id,
            Arc::clone(coordinator),
            Arc::clone(driver),
            Some(SwitchRecord {
                previous: current,
                selected,
            }),
        ))
    }

    struct SystemTisDriver {
        app: AppHandle,
    }

    impl TisDriver for SystemTisDriver {
        type Source = OwnedTisSource;

        fn dispatch_main(&self, work: MainWork) -> Result<(), String> {
            self.app.run_on_main_thread(work).map_err(|e| e.to_string())
        }

        fn current_source(&self) -> Option<Self::Source> {
            // SAFETY: Called exclusively on the macOS main thread per TextInputSources.h.
            // `TISCopyCurrentKeyboardInputSource` follows the Copy rule (+1 retain count).
            OwnedTisSource::from_raw(unsafe { TISCopyCurrentKeyboardInputSource() })
        }

        fn is_ascii_capable(&self, source: &Self::Source) -> bool {
            // SAFETY: Called on main thread; `source.as_raw()` is a valid non-null TISInputSourceRef.
            unsafe { tis_bool_property(source.as_raw(), kTISPropertyInputSourceIsASCIICapable) }
        }

        fn sources_match(&self, a: &Self::Source, b: &Self::Source) -> bool {
            // SAFETY: Called on main thread; both sources are valid non-null TISInputSourceRefs.
            unsafe { tis_sources_match(a.as_raw(), b.as_raw()) }
        }

        fn select_ascii_source(&self) -> Result<Self::Source, TisError> {
            // SAFETY: Called exclusively on the macOS main thread per TextInputSources.h.
            unsafe { select_ascii_source_on_main() }
        }

        fn select_source(&self, source: &Self::Source) -> Result<(), TisError> {
            // SAFETY: Called on main thread; `source.as_raw()` is a valid non-null TISInputSourceRef.
            let status = unsafe { TISSelectInputSource(source.as_raw()) };
            if status != 0 {
                return Err(TisError::SelectFailed(status));
            }
            Ok(())
        }
    }

    /// Owned session lease for temporarily using an ASCII-capable macOS keyboard input source.
    ///
    /// Does not switch or hold ownership if the active input source is already ASCII-capable (e.g.
    /// Dvorak, US, ABC). Only one switching lease may be active at a time; overlapping acquires
    /// fail with [`TisError::Busy`] without disturbing the active owner. Restores only when this
    /// lease actually switched and the current input source is still what this lease selected.
    /// Dropping an unrestored lease schedules the same guarded restore on the main thread.
    pub struct InputSourceLease(ManagedLease<SystemTisDriver>);

    impl InputSourceLease {
        pub async fn acquire_ascii(app: &AppHandle) -> Result<Self, TisError> {
            let driver = Arc::new(SystemTisDriver { app: app.clone() });
            acquire_with_driver(driver, system_coordinator())
                .await
                .map(Self)
        }

        pub async fn restore(&self) -> Result<(), TisError> {
            self.0.restore().await
        }
    }

    /// Reads a `CFBooleanRef` property from a `TISInputSourceRef`.
    ///
    /// # Safety
    /// - Must be called on the macOS main thread.
    /// - `source` must be a valid non-null `TISInputSourceRef`.
    /// - `key` must be a valid `kTISProperty*` `CFStringRef` constant.
    unsafe fn tis_bool_property(source: TISInputSourceRef, key: CFStringRef) -> bool {
        // SAFETY: Caller guarantees main thread and valid non-null `source` / `key`.
        // Per TextInputSources.h, `TISGetInputSourceProperty` follows the Get rule (do not release).
        let value = unsafe { TISGetInputSourceProperty(source, key) };
        if value.is_null() {
            return false;
        }
        // SAFETY: `value` is non-null; verify its CFTypeID before calling `CFBooleanGetValue`.
        unsafe { CFGetTypeID(value) == CFBooleanGetTypeID() && CFBooleanGetValue(value) != 0 }
    }

    /// Checks whether `source` is an enabled, programmatically selectable ASCII-capable source.
    ///
    /// # Safety
    /// - Must be called on the macOS main thread.
    /// - `source` must be a valid non-null `TISInputSourceRef`.
    unsafe fn is_selectable_ascii_source(source: TISInputSourceRef) -> bool {
        // SAFETY: Caller guarantees main thread and valid non-null `source`.
        unsafe {
            tis_bool_property(source, kTISPropertyInputSourceIsASCIICapable)
                && tis_bool_property(source, kTISPropertyInputSourceIsEnabled)
                && tis_bool_property(source, kTISPropertyInputSourceIsSelectCapable)
        }
    }

    /// Compares two `TISInputSourceRef`s by `kTISPropertyInputSourceID` when available, falling
    /// back to `CFEqual` on the input source objects themselves.
    ///
    /// # Safety
    /// - Must be called on the macOS main thread.
    /// - Both `a` and `b` must be valid non-null `TISInputSourceRef`s.
    unsafe fn tis_sources_match(a: TISInputSourceRef, b: TISInputSourceRef) -> bool {
        // SAFETY: Caller guarantees main thread and valid non-null `a` and `b`.
        // `TISGetInputSourceProperty` follows the Get rule (do not release).
        let id_a = unsafe { TISGetInputSourceProperty(a, kTISPropertyInputSourceID) };
        let id_b = unsafe { TISGetInputSourceProperty(b, kTISPropertyInputSourceID) };
        if !id_a.is_null() && !id_b.is_null() {
            // SAFETY: Both `id_a` and `id_b` are non-null CF objects.
            return unsafe { CFEqual(id_a, id_b) != 0 };
        }
        // SAFETY: Both `a` and `b` are non-null CF objects (`TISInputSourceRef`).
        unsafe { CFEqual(a.cast_const(), b.cast_const()) != 0 }
    }

    /// Attempts to select `candidate` if it is enabled, selectable, and ASCII-capable.
    ///
    /// # Safety
    /// - Must be called on the macOS main thread.
    unsafe fn try_select_ascii_candidate(
        candidate: OwnedTisSource,
    ) -> Result<Option<OwnedTisSource>, i32> {
        // SAFETY: Main thread; `candidate.as_raw()` is valid non-null.
        if !unsafe { is_selectable_ascii_source(candidate.as_raw()) } {
            return Ok(None);
        }
        // SAFETY: Main thread; `candidate.as_raw()` is valid non-null.
        let status = unsafe { TISSelectInputSource(candidate.as_raw()) };
        if status == 0 {
            Ok(Some(candidate))
        } else {
            Err(status)
        }
    }

    /// Selects an enabled, selectable ASCII-capable keyboard input source in preference order:
    /// 1. Most-recently-used ASCII-capable input source (`TISCopyCurrentASCIICapableKeyboardInputSource`)
    /// 2. Enabled English input source (`TISCopyInputSourceForLanguage("en")`)
    /// 3. First selectable entry in `TISCreateASCIICapableInputSourceList()`
    ///
    /// # Safety
    /// - Must be called on the macOS main thread per `TextInputSources.h`.
    unsafe fn select_ascii_source_on_main() -> Result<OwnedTisSource, TisError> {
        let mut last_select_error: Option<i32> = None;

        // 1. Prefer the user's most-recently-used ASCII-capable input source (preserves Dvorak,
        //    German, Japanese Romaji, etc., rather than forcing US/ABC).
        // SAFETY: Main thread; Copy rule (+1 retain count wrapped by `OwnedTisSource`).
        if let Some(mru) =
            OwnedTisSource::from_raw(unsafe { TISCopyCurrentASCIICapableKeyboardInputSource() })
        {
            match unsafe { try_select_ascii_candidate(mru) } {
                Ok(Some(selected)) => return Ok(selected),
                Ok(None) => {}
                Err(status) => last_select_error = Some(status),
            }
        }

        // 2. Fallback to the system's preferred enabled English input source.
        let lang_bytes = b"en\0";
        // SAFETY: `lang_bytes` is a NUL-terminated ASCII C string. Create rule (+1 retain).
        let lang = unsafe {
            CFStringCreateWithCString(
                std::ptr::null(),
                lang_bytes.as_ptr().cast::<c_char>(),
                K_CF_STRING_ENCODING_ASCII,
            )
        };
        if !lang.is_null() {
            // SAFETY: Main thread; `lang` is a valid CFStringRef. Copy rule (+1 retain).
            let en = OwnedTisSource::from_raw(unsafe { TISCopyInputSourceForLanguage(lang) });
            // SAFETY: `lang` is non-null and owned by us.
            unsafe { CFRelease(lang) };
            if let Some(en) = en {
                match unsafe { try_select_ascii_candidate(en) } {
                    Ok(Some(selected)) => return Ok(selected),
                    Ok(None) => {}
                    Err(status) => last_select_error = Some(status),
                }
            }
        }

        // 3. Final fallback: scan enabled ASCII-capable keyboard input sources.
        // SAFETY: Main thread; Create rule (+1 retain count, released below).
        let list = unsafe { TISCreateASCIICapableInputSourceList() };
        if !list.is_null() {
            // SAFETY: `list` is a valid non-null CFArrayRef of TISInputSourceRef.
            let count = unsafe { CFArrayGetCount(list) };
            for idx in 0..count {
                // SAFETY: `0 <= idx < count`; follows Get rule so we retain before wrapping.
                let elem = unsafe { CFArrayGetValueAtIndex(list, idx) };
                if elem.is_null() {
                    continue;
                }
                // SAFETY: `elem` is non-null; `CFRetain` gives `OwnedTisSource` its own +1 retain.
                let retained = unsafe { CFRetain(elem) }.cast_mut();
                let Some(candidate) = OwnedTisSource::from_raw(retained) else {
                    continue;
                };
                match unsafe { try_select_ascii_candidate(candidate) } {
                    Ok(Some(selected)) => {
                        // SAFETY: `list` is non-null and owned by us.
                        unsafe { CFRelease(list) };
                        return Ok(selected);
                    }
                    Ok(None) => {}
                    Err(status) => last_select_error = Some(status),
                }
            }
            // SAFETY: `list` is non-null and owned by us.
            unsafe { CFRelease(list) };
        }

        match last_select_error {
            Some(status) => Err(TisError::SelectFailed(status)),
            None => Err(TisError::AsciiSourceNotFound),
        }
    }

    use crate::event_tap::{
        CFRelease, CGEventCreateKeyboardEvent, CGEventKeyboardSetUnicodeString, CGEventPost,
        CGEventSetFlags, CGEventSourceCreate, CgEventFlags, CgEventSourceStateId,
        CgEventTapLocation, CgKeyCode,
    };

    type CFAllocatorRef = *const c_void;
    type CFArrayRef = *const c_void;
    type CFIndex = isize;
    type CFStringEncoding = u32;
    type CFStringRef = *const c_void;
    type CFTypeID = usize;
    type CFTypeRef = *const c_void;
    type TISInputSourceRef = *mut c_void;

    const KCG_HID_EVENT_TAP: CgEventTapLocation = 0;
    const KCG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE: CgEventSourceStateId = 1;
    const K_CF_STRING_ENCODING_ASCII: CFStringEncoding = 0x0600;
    const KCG_EVENT_FLAG_MASK_SHIFT: CgEventFlags = 0x00020000;
    const KEY_RETURN: CgKeyCode = 36;

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFArrayGetCount(array: CFArrayRef) -> CFIndex;
        fn CFArrayGetValueAtIndex(array: CFArrayRef, idx: CFIndex) -> *const c_void;
        fn CFBooleanGetTypeID() -> CFTypeID;
        fn CFBooleanGetValue(boolean: CFTypeRef) -> u8;
        fn CFEqual(cf1: CFTypeRef, cf2: CFTypeRef) -> u8;
        fn CFGetTypeID(cf: CFTypeRef) -> CFTypeID;
        fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
        fn CFStringCreateWithCString(
            alloc: CFAllocatorRef,
            c_str: *const c_char,
            encoding: CFStringEncoding,
        ) -> CFStringRef;
    }

    #[link(name = "Carbon", kind = "framework")]
    extern "C" {
        fn IsSecureEventInputEnabled() -> i32;
        fn TISCopyCurrentKeyboardInputSource() -> TISInputSourceRef;
        fn TISCopyCurrentASCIICapableKeyboardInputSource() -> TISInputSourceRef;
        fn TISCopyInputSourceForLanguage(lang: CFStringRef) -> TISInputSourceRef;
        fn TISCreateASCIICapableInputSourceList() -> CFArrayRef;
        fn TISSelectInputSource(source: TISInputSourceRef) -> i32;
        fn TISGetInputSourceProperty(source: TISInputSourceRef, key: CFStringRef) -> *const c_void;
        static kTISPropertyInputSourceID: CFStringRef;
        static kTISPropertyInputSourceIsASCIICapable: CFStringRef;
        static kTISPropertyInputSourceIsEnabled: CFStringRef;
        static kTISPropertyInputSourceIsSelectCapable: CFStringRef;
    }
}

pub(crate) use macos_impl::{
    is_secure_input_enabled, post_keystroke, type_unicode_chunk_with_sender_and_cancel,
    InputSourceLease,
};

#[cfg(test)]
mod tests {
    use super::TypeError;

    #[test]
    fn long_unicode_runs_preserve_scalar_and_line_boundaries() {
        use super::macos_impl::unicode_event_end;

        let text = format!("{}尾🙂 \r\n", "界🙂a".repeat(10_000));
        let mut rest = text.as_str();
        while !rest.starts_with('\r') {
            let end = unicode_event_end(rest);
            let chunk = &rest[..end];
            assert!((1..=20).contains(&chunk.encode_utf16().count()));
            assert_ne!(chunk, " ");
            rest = &rest[end..];
        }
        assert_eq!(rest, "\r\n");
        for suffix in ["", "\r", "\n", "\r\n"] {
            let line = format!("{}🙂 {suffix}", "a".repeat(18));
            assert_eq!(unicode_event_end(&line), 18);
            assert_eq!(unicode_event_end(&line[18..]), "🙂 ".len());
        }
    }

    #[test]

    fn newline_defaults_to_safe_auto_fallback() {
        use super::macos_impl::{classify_mac_keystroke, MacKeystroke};
        use crate::types::MacosNewlineMode;

        let mode = MacosNewlineMode::default();
        assert_eq!(mode, MacosNewlineMode::Auto, "默认必须按前台应用解析");
        assert_eq!(
            classify_mac_keystroke('\n', mode),
            MacKeystroke::ShiftReturn
        );
        assert_eq!(classify_mac_keystroke('\r', mode), MacKeystroke::Swallow);
        for ch in ['a', '中', '，', ' ', '\t', '😀'] {
            assert_eq!(
                classify_mac_keystroke(ch, mode),
                MacKeystroke::Unicode,
                "{ch:?} 应当走普通 Unicode 路径"
            );
        }
    }

    #[test]

    fn return_mode_sends_a_plain_return_for_style_packs_that_want_it() {
        use super::macos_impl::{classify_mac_keystroke, MacKeystroke};
        use crate::types::MacosNewlineMode;

        assert_eq!(
            classify_mac_keystroke('\n', MacosNewlineMode::Return),
            MacKeystroke::Return
        );
        assert_eq!(
            classify_mac_keystroke('中', MacosNewlineMode::Return),
            MacKeystroke::Unicode
        );
    }

    #[test]

    fn line_feed_mode_sends_unicode_newline_for_terminal_tuis() {
        use super::macos_impl::{classify_mac_keystroke, MacKeystroke};
        use crate::types::MacosNewlineMode;

        assert_eq!(
            classify_mac_keystroke('\n', MacosNewlineMode::LineFeed),
            MacKeystroke::LineFeed
        );
    }

    #[test]

    fn every_char_counts_toward_typed_chars_including_swallowed_ones() {
        use super::macos_impl::{
            classify_mac_keystroke, type_unicode_chunk_with_sender, MacKeystroke,
        };
        use crate::types::MacosNewlineMode;

        for mode in [
            MacosNewlineMode::Auto,
            MacosNewlineMode::ShiftReturn,
            MacosNewlineMode::LineFeed,
            MacosNewlineMode::Return,
        ] {
            let text = "上半句\r\n\r\n下半句";
            let classified: Vec<_> = text
                .chars()
                .map(|ch| classify_mac_keystroke(ch, mode))
                .collect();
            assert_eq!(
                classified.len(),
                text.chars().count(),
                "{mode:?} 下计数必须守恒"
            );
            assert_eq!(
                classified
                    .iter()
                    .filter(|&&kind| kind == MacKeystroke::Swallow)
                    .count(),
                2
            );
            let typed = type_unicode_chunk_with_sender(text, mode, |_, _| Ok(())).unwrap();
            assert_eq!(typed, text.chars().count(), "{mode:?} 下计数必须守恒");
        }
    }

    #[test]

    fn mac_sender_seam_reports_consumed_prefix() {
        use super::macos_impl::{type_unicode_chunk_with_sender, MacKeystroke};
        use crate::types::MacosNewlineMode;

        let mut sent = Vec::new();
        let n =
            type_unicode_chunk_with_sender("胶囊\r样式", MacosNewlineMode::Auto, |ch, kind| {
                if kind != MacKeystroke::Swallow {
                    sent.push(ch.to_string());
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(n, 5);
        assert_eq!(sent.concat(), "胶囊样式");

        let mut calls = 0;
        let err =
            type_unicode_chunk_with_sender("胶\r囊样式", MacosNewlineMode::Auto, |_, _| {
                calls += 1;
                if calls == 3 {
                    Err(TypeError::SecureInputActive)
                } else {
                    Ok(())
                }
            })
            .unwrap_err();
        assert_eq!(err.typed_chars(), 2);
    }

    #[test]

    fn unicode_runs_preserve_indentation_and_utf16_boundaries() {
        use super::macos_impl::{type_unicode_chunk_with_sender, MacKeystroke};
        use crate::types::MacosNewlineMode;
        for text in [
            "1. 变更说明\n   (a) 相比上一个 Beta 版本",
            "1234567890123456789😀  尾部",
            "12345678901234567890 ",
            "                     ",
        ] {
            let mut received = String::new();
            let count =
                type_unicode_chunk_with_sender(text, MacosNewlineMode::Auto, |chunk, kind| {
                    assert!(chunk.encode_utf16().count() <= 20);
                    assert_ne!(chunk, " ", "do not isolate spaces from their text run");
                    if kind == MacKeystroke::Unicode {
                        assert!(!chunk.contains('\n'));
                    }
                    received.push_str(chunk);
                    Ok(())
                })
                .unwrap();
            assert_eq!(received, text);
            assert_eq!(count, text.chars().count());
        }
    }

    #[test]

    fn partial_unicode_run_counts_scalars_not_utf16_units() {
        use super::macos_impl::type_unicode_chunk_with_sender;
        use crate::types::MacosNewlineMode;
        let text = format!("{}tail", "😀".repeat(10));
        let mut calls = 0;
        let error = type_unicode_chunk_with_sender(&text, MacosNewlineMode::Auto, |_, _| {
            calls += 1;
            if calls == 2 {
                Err(TypeError::EventAllocFailed)
            } else {
                Ok(())
            }
        })
        .unwrap_err();
        assert_eq!(error.typed_chars(), 10);
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct FakeSource {
        id: &'static str,
        ascii_capable: bool,
    }

    const SRC_PINYIN: FakeSource = FakeSource {
        id: "com.apple.inputmethod.SCIM.ITABC",
        ascii_capable: false,
    };
    const SRC_JAPANESE: FakeSource = FakeSource {
        id: "com.apple.inputmethod.Kotoeri.RomajiTyping.Japanese",
        ascii_capable: false,
    };
    const SRC_DVORAK: FakeSource = FakeSource {
        id: "com.apple.keylayout.Dvorak",
        ascii_capable: true,
    };
    const SRC_US: FakeSource = FakeSource {
        id: "com.apple.keylayout.US",
        ascii_capable: true,
    };
    const SRC_ABC: FakeSource = FakeSource {
        id: "com.apple.keylayout.ABC",
        ascii_capable: true,
    };

    struct TrackedSource {
        source: FakeSource,
        live_handles: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl Drop for TrackedSource {
        fn drop(&mut self) {
            self.live_handles
                .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    struct FakeTisState {
        current: Option<FakeSource>,
        ascii_target: Result<FakeSource, super::TisError>,
        restore_error: Option<super::TisError>,
        dispatch_fail: bool,
        queue: std::collections::VecDeque<Box<dyn FnOnce() + Send + 'static>>,
        select_log: Vec<&'static str>,
        on_select_ascii: Option<Box<dyn FnOnce() + Send>>,
        on_select_source: Option<Box<dyn FnOnce() + Send>>,
    }

    struct FakeTisDriver {
        state: parking_lot::Mutex<FakeTisState>,
        live_handles: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl FakeTisDriver {
        fn new(
            current: Option<FakeSource>,
            ascii_target: Result<FakeSource, super::TisError>,
        ) -> std::sync::Arc<Self> {
            std::sync::Arc::new(Self {
                state: parking_lot::Mutex::new(FakeTisState {
                    current,
                    ascii_target,
                    restore_error: None,
                    dispatch_fail: false,
                    queue: std::collections::VecDeque::new(),
                    select_log: Vec::new(),
                    on_select_ascii: None,
                    on_select_source: None,
                }),
                live_handles: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            })
        }

        fn mint(&self, source: FakeSource) -> TrackedSource {
            self.live_handles
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            TrackedSource {
                source,
                live_handles: std::sync::Arc::clone(&self.live_handles),
            }
        }

        fn set_current(&self, source: Option<FakeSource>) {
            self.state.lock().current = source;
        }

        fn current(&self) -> Option<FakeSource> {
            self.state.lock().current
        }

        fn set_ascii_target(&self, target: Result<FakeSource, super::TisError>) {
            self.state.lock().ascii_target = target;
        }

        fn set_restore_error(&self, error: Option<super::TisError>) {
            self.state.lock().restore_error = error;
        }

        fn set_dispatch_fail(&self, fail: bool) {
            self.state.lock().dispatch_fail = fail;
        }

        fn set_on_select_ascii(&self, hook: impl FnOnce() + Send + 'static) {
            self.state.lock().on_select_ascii = Some(Box::new(hook));
        }

        fn set_on_select_source(&self, hook: impl FnOnce() + Send + 'static) {
            self.state.lock().on_select_source = Some(Box::new(hook));
        }

        fn pending_tasks(&self) -> usize {
            self.state.lock().queue.len()
        }

        fn drain_main(&self) -> usize {
            let mut ran = 0;
            loop {
                let next = self.state.lock().queue.pop_front();
                let Some(task) = next else {
                    break;
                };
                task();
                ran += 1;
            }
            ran
        }

        fn select_log(&self) -> Vec<&'static str> {
            self.state.lock().select_log.clone()
        }

        fn live_handles(&self) -> usize {
            self.live_handles.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl super::macos_impl::TisDriver for FakeTisDriver {
        type Source = TrackedSource;

        fn dispatch_main(&self, work: Box<dyn FnOnce() + Send + 'static>) -> Result<(), String> {
            let mut state = self.state.lock();
            if state.dispatch_fail {
                return Err("main thread unavailable".into());
            }
            state.queue.push_back(work);
            Ok(())
        }

        fn current_source(&self) -> Option<Self::Source> {
            let current = self.state.lock().current?;
            Some(self.mint(current))
        }

        fn is_ascii_capable(&self, source: &Self::Source) -> bool {
            source.source.ascii_capable
        }

        fn sources_match(&self, a: &Self::Source, b: &Self::Source) -> bool {
            a.source.id == b.source.id
        }

        fn select_ascii_source(&self) -> Result<Self::Source, super::TisError> {
            let (result, hook) = {
                let mut state = self.state.lock();
                match state.ascii_target.clone() {
                    Ok(target) => {
                        state.current = Some(target);
                        state.select_log.push(target.id);
                        (Ok(target), state.on_select_ascii.take())
                    }
                    Err(error) => (Err(error), None),
                }
            };
            if let Some(hook) = hook {
                hook();
            }
            result.map(|target| self.mint(target))
        }

        fn select_source(&self, source: &Self::Source) -> Result<(), super::TisError> {
            let (error, hook) = {
                let mut state = self.state.lock();
                if let Some(error) = state.restore_error.clone() {
                    (Some(error), None)
                } else {
                    state.current = Some(source.source);
                    state.select_log.push(source.source.id);
                    (None, state.on_select_source.take())
                }
            };
            if let Some(hook) = hook {
                hook();
            }
            match error {
                Some(error) => Err(error),
                None => Ok(()),
            }
        }
    }

    async fn acquire_ready(
        driver: &std::sync::Arc<FakeTisDriver>,
        coordinator: &std::sync::Arc<super::macos_impl::LeaseCoordinator>,
    ) -> Result<super::macos_impl::ManagedLease<FakeTisDriver>, super::TisError> {
        let mut acquire = Box::pin(super::macos_impl::acquire_with_driver(
            std::sync::Arc::clone(driver),
            std::sync::Arc::clone(coordinator),
        ));
        assert!(futures_util::poll!(acquire.as_mut()).is_pending());
        assert_eq!(driver.drain_main(), 1);
        acquire.await
    }

    async fn restore_ready(
        driver: &std::sync::Arc<FakeTisDriver>,
        lease: &super::macos_impl::ManagedLease<FakeTisDriver>,
    ) -> Result<(), super::TisError> {
        let mut restore = Box::pin(lease.restore());
        assert!(futures_util::poll!(restore.as_mut()).is_pending());
        assert_eq!(driver.drain_main(), 1);
        restore.await
    }

    fn assert_reentrant_acquire_busy(
        driver: &std::sync::Arc<FakeTisDriver>,
        coordinator: &std::sync::Arc<super::macos_impl::LeaseCoordinator>,
    ) {
        use std::future::Future;
        use std::task::{Context, Poll, Waker};

        let mut b = Box::pin(super::macos_impl::acquire_with_driver(
            std::sync::Arc::clone(driver),
            std::sync::Arc::clone(coordinator),
        ));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(b.as_mut().poll(&mut cx).is_pending());
        assert_eq!(driver.drain_main(), 1);
        assert!(matches!(
            b.as_mut().poll(&mut cx),
            Poll::Ready(Err(super::TisError::Busy))
        ));
    }

    #[tokio::test]
    async fn already_ascii_layout_never_switches_or_grabs_ownership() {
        use super::macos_impl::LeaseCoordinator;
        use std::sync::Arc;

        for layout in [SRC_DVORAK, SRC_US] {
            let driver = FakeTisDriver::new(Some(layout), Ok(SRC_ABC));
            let coordinator = Arc::new(LeaseCoordinator::new());

            let lease_a = acquire_ready(&driver, &coordinator).await.unwrap();
            let lease_b = acquire_ready(&driver, &coordinator).await.unwrap();
            assert!(!lease_a.did_switch());
            assert!(!lease_b.did_switch());
            assert_eq!(driver.current(), Some(layout));
            assert!(driver.select_log().is_empty());

            // Since neither ASCII lease holds ownership, a later switch on Pinyin still succeeds
            // and is unaffected when the ASCII leases restore or drop.
            driver.set_current(Some(SRC_PINYIN));
            let lease_c = acquire_ready(&driver, &coordinator).await.unwrap();
            assert!(lease_c.did_switch());
            assert_eq!(driver.current(), Some(SRC_ABC));

            lease_a.restore().await.unwrap();
            drop(lease_b);
            assert_eq!(driver.pending_tasks(), 0);
            assert_eq!(driver.current(), Some(SRC_ABC));

            restore_ready(&driver, &lease_c).await.unwrap();
            assert_eq!(driver.current(), Some(SRC_PINYIN));
            assert_eq!(driver.select_log(), vec![SRC_ABC.id, SRC_PINYIN.id]);
            assert_eq!(driver.live_handles(), 0);
        }
    }

    #[tokio::test]
    async fn non_ascii_source_switches_once_and_respects_user_manual_switch() {
        use super::macos_impl::LeaseCoordinator;
        use std::sync::Arc;

        let driver = FakeTisDriver::new(Some(SRC_PINYIN), Ok(SRC_DVORAK));
        let coordinator = Arc::new(LeaseCoordinator::new());

        let lease = acquire_ready(&driver, &coordinator).await.unwrap();
        assert!(lease.did_switch());
        assert_eq!(driver.current(), Some(SRC_DVORAK));
        assert_eq!(driver.select_log(), vec![SRC_DVORAK.id]);

        restore_ready(&driver, &lease).await.unwrap();
        assert_eq!(driver.current(), Some(SRC_PINYIN));
        assert_eq!(driver.select_log(), vec![SRC_DVORAK.id, SRC_PINYIN.id]);

        // Double restore and subsequent drop must be strict no-ops.
        lease.restore().await.unwrap();
        assert_eq!(driver.pending_tasks(), 0);
        drop(lease);
        assert_eq!(driver.pending_tasks(), 0);
        assert_eq!(driver.live_handles(), 0);

        // User manual switch during active lease takes precedence over restore.
        let driver = FakeTisDriver::new(Some(SRC_PINYIN), Ok(SRC_ABC));
        let coordinator = Arc::new(LeaseCoordinator::new());
        let lease = acquire_ready(&driver, &coordinator).await.unwrap();
        driver.set_current(Some(SRC_JAPANESE));
        restore_ready(&driver, &lease).await.unwrap();
        assert_eq!(driver.current(), Some(SRC_JAPANESE));
        assert_eq!(driver.select_log(), vec![SRC_ABC.id]);
        drop(lease);
        assert_eq!(driver.live_handles(), 0);
    }

    #[tokio::test]
    async fn overlapping_acquires_fail_busy_without_revoking_active_owner() {
        use super::macos_impl::{acquire_with_driver, LeaseCoordinator};
        use std::sync::Arc;

        let driver = FakeTisDriver::new(Some(SRC_PINYIN), Ok(SRC_ABC));
        let coordinator = Arc::new(LeaseCoordinator::new());

        let lease_a = acquire_ready(&driver, &coordinator).await.unwrap();
        assert!(lease_a.did_switch());
        assert_eq!(driver.current(), Some(SRC_ABC));

        // B sees ABC (ASCII), fails Busy, and must not take ownership or invalidate A.
        assert_eq!(
            acquire_ready(&driver, &coordinator).await.err(),
            Some(super::TisError::Busy)
        );
        // B also fails Busy without querying/switching when target fails or current is missing.
        driver.set_ascii_target(Err(super::TisError::SelectFailed(-50)));
        assert_eq!(
            acquire_ready(&driver, &coordinator).await.err(),
            Some(super::TisError::Busy)
        );
        driver.set_current(None);
        assert_eq!(
            acquire_ready(&driver, &coordinator).await.err(),
            Some(super::TisError::Busy)
        );
        driver.set_current(Some(SRC_ABC));
        driver.set_ascii_target(Ok(SRC_ABC));

        // Cancelled overlapping B leaves A intact.
        let mut cancelled_b = Box::pin(acquire_with_driver(
            Arc::clone(&driver),
            Arc::clone(&coordinator),
        ));
        assert!(futures_util::poll!(cancelled_b.as_mut()).is_pending());
        drop(cancelled_b);
        assert_eq!(driver.drain_main(), 1);
        assert_eq!(driver.select_log(), vec![SRC_ABC.id]);

        // A still restores ABC -> Pinyin, after which C can acquire normally.
        restore_ready(&driver, &lease_a).await.unwrap();
        assert_eq!(driver.current(), Some(SRC_PINYIN));
        assert_eq!(driver.select_log(), vec![SRC_ABC.id, SRC_PINYIN.id]);
        drop(lease_a);

        let lease_c = acquire_ready(&driver, &coordinator).await.unwrap();
        assert!(lease_c.did_switch());
        restore_ready(&driver, &lease_c).await.unwrap();
        assert_eq!(driver.current(), Some(SRC_PINYIN));
        assert_eq!(driver.live_handles(), 0);

        // Ownership stays held while A's drop-triggered restore is still queued behind B.
        let lease_a = acquire_ready(&driver, &coordinator).await.unwrap();
        let mut queued_b = Box::pin(acquire_with_driver(
            Arc::clone(&driver),
            Arc::clone(&coordinator),
        ));
        assert!(futures_util::poll!(queued_b.as_mut()).is_pending());
        drop(lease_a);
        assert_eq!(driver.pending_tasks(), 2);
        assert_eq!(driver.drain_main(), 2);
        assert_eq!(queued_b.await.err(), Some(super::TisError::Busy));
        assert_eq!(driver.current(), Some(SRC_PINYIN));

        let lease_c = acquire_ready(&driver, &coordinator).await.unwrap();
        assert!(lease_c.did_switch());
        restore_ready(&driver, &lease_c).await.unwrap();
        assert_eq!(driver.current(), Some(SRC_PINYIN));
        assert_eq!(driver.live_handles(), 0);
    }

    #[tokio::test]
    async fn dropped_acquire_future_cleans_up_at_every_stage() {
        use super::macos_impl::{acquire_with_driver, LeaseCoordinator};
        use std::sync::Arc;

        // 1. Dropped before main runs: never switches and does not block subsequent acquire.
        let driver = FakeTisDriver::new(Some(SRC_PINYIN), Ok(SRC_ABC));
        let coordinator = Arc::new(LeaseCoordinator::new());
        let mut acquire = Box::pin(acquire_with_driver(
            Arc::clone(&driver),
            Arc::clone(&coordinator),
        ));
        assert!(futures_util::poll!(acquire.as_mut()).is_pending());
        drop(acquire);
        assert_eq!(driver.drain_main(), 1);
        assert_eq!(driver.current(), Some(SRC_PINYIN));
        assert!(driver.select_log().is_empty());
        assert_eq!(driver.live_handles(), 0);

        // 2. Dropped mid-switch while current is still selected: rolls back inline and releases.
        let mut acquire = Box::pin(acquire_with_driver(
            Arc::clone(&driver),
            Arc::clone(&coordinator),
        ));
        assert!(futures_util::poll!(acquire.as_mut()).is_pending());
        let acquire_slot = Arc::new(parking_lot::Mutex::new(Some(acquire)));
        let drop_slot = Arc::clone(&acquire_slot);
        driver.set_on_select_ascii(move || {
            drop(drop_slot.lock().take());
        });
        assert_eq!(driver.drain_main(), 1);
        assert_eq!(driver.current(), Some(SRC_PINYIN));
        assert_eq!(driver.select_log(), vec![SRC_ABC.id, SRC_PINYIN.id]);
        assert_eq!(driver.pending_tasks(), 0);
        assert_eq!(driver.live_handles(), 0);

        // 3. Dropped mid-switch after user already changed layout: preserves user's choice.
        let mut acquire = Box::pin(acquire_with_driver(
            Arc::clone(&driver),
            Arc::clone(&coordinator),
        ));
        assert!(futures_util::poll!(acquire.as_mut()).is_pending());
        let acquire_slot = Arc::new(parking_lot::Mutex::new(Some(acquire)));
        let drop_slot = Arc::clone(&acquire_slot);
        let hook_driver = Arc::clone(&driver);
        driver.set_on_select_ascii(move || {
            hook_driver.set_current(Some(SRC_JAPANESE));
            drop(drop_slot.lock().take());
        });
        assert_eq!(driver.drain_main(), 1);
        assert_eq!(driver.current(), Some(SRC_JAPANESE));
        assert_eq!(
            driver.select_log(),
            vec![SRC_ABC.id, SRC_PINYIN.id, SRC_ABC.id]
        );
        assert_eq!(driver.pending_tasks(), 0);
        assert_eq!(driver.live_handles(), 0);

        // 4. Dropped after main sent `Ok(lease)`: buffered lease drop schedules guarded restore.
        driver.set_current(Some(SRC_PINYIN));
        let mut acquire = Box::pin(acquire_with_driver(
            Arc::clone(&driver),
            Arc::clone(&coordinator),
        ));
        assert!(futures_util::poll!(acquire.as_mut()).is_pending());
        assert_eq!(driver.drain_main(), 1);
        assert_eq!(driver.current(), Some(SRC_ABC));
        drop(acquire);
        assert_eq!(driver.pending_tasks(), 1);
        assert_eq!(driver.drain_main(), 1);
        assert_eq!(driver.current(), Some(SRC_PINYIN));
        assert_eq!(driver.live_handles(), 0);
    }

    #[tokio::test]
    async fn reentrant_acquire_and_cancel_preserve_single_ownership() {
        use super::macos_impl::{acquire_with_driver, LeaseCoordinator};
        use std::sync::Arc;

        // 1. Re-entrant B during A's switch is rejected Busy; A completes and restores Pinyin.
        let driver = FakeTisDriver::new(Some(SRC_PINYIN), Ok(SRC_ABC));
        let coordinator = Arc::new(LeaseCoordinator::new());
        let hook_driver = Arc::clone(&driver);
        let hook_coord = Arc::clone(&coordinator);
        driver.set_on_select_ascii(move || {
            assert_reentrant_acquire_busy(&hook_driver, &hook_coord);
        });
        let lease_a = acquire_ready(&driver, &coordinator).await.unwrap();
        assert!(lease_a.did_switch());
        assert_eq!(driver.current(), Some(SRC_ABC));

        // 2. Re-entrant B during A's restore is rejected Busy; A finishes restoring Pinyin.
        let hook_driver = Arc::clone(&driver);
        let hook_coord = Arc::clone(&coordinator);
        driver.set_on_select_source(move || {
            assert_reentrant_acquire_busy(&hook_driver, &hook_coord);
        });
        restore_ready(&driver, &lease_a).await.unwrap();
        assert_eq!(driver.current(), Some(SRC_PINYIN));
        assert_eq!(driver.select_log(), vec![SRC_ABC.id, SRC_PINYIN.id]);
        drop(lease_a);

        // 3. Re-entrant B + cancelling A mid-switch: B still fails Busy while A rolls back;
        //    once A finishes rolling back, a new session C acquires cleanly.
        let mut acquire_a = Box::pin(acquire_with_driver(
            Arc::clone(&driver),
            Arc::clone(&coordinator),
        ));
        assert!(futures_util::poll!(acquire_a.as_mut()).is_pending());
        let acquire_slot = Arc::new(parking_lot::Mutex::new(Some(acquire_a)));
        let drop_slot = Arc::clone(&acquire_slot);
        let hook_driver = Arc::clone(&driver);
        let hook_coord = Arc::clone(&coordinator);
        driver.set_on_select_ascii(move || {
            assert_reentrant_acquire_busy(&hook_driver, &hook_coord);
            drop(drop_slot.lock().take());
        });
        assert_eq!(driver.drain_main(), 1);
        assert_eq!(driver.current(), Some(SRC_PINYIN));

        let lease_c = acquire_ready(&driver, &coordinator).await.unwrap();
        restore_ready(&driver, &lease_c).await.unwrap();
        assert_eq!(driver.current(), Some(SRC_PINYIN));
        assert_eq!(driver.live_handles(), 0);
    }

    #[tokio::test]
    async fn late_queued_acquire_superseded_by_newer_session_never_switches() {
        use super::macos_impl::{acquire_with_driver, LeaseCoordinator};
        use std::sync::Arc;

        let driver = FakeTisDriver::new(Some(SRC_PINYIN), Ok(SRC_ABC));
        let coordinator = Arc::new(LeaseCoordinator::new());

        let mut first = Box::pin(acquire_with_driver(
            Arc::clone(&driver),
            Arc::clone(&coordinator),
        ));
        assert!(futures_util::poll!(first.as_mut()).is_pending());

        let mut second = Box::pin(acquire_with_driver(
            Arc::clone(&driver),
            Arc::clone(&coordinator),
        ));
        assert!(futures_util::poll!(second.as_mut()).is_pending());

        assert_eq!(driver.drain_main(), 2);
        assert_eq!(first.await.err(), Some(super::TisError::Superseded));
        let lease2 = second.await.unwrap();
        assert_eq!(driver.select_log(), vec![SRC_ABC.id]);
        assert_eq!(driver.current(), Some(SRC_ABC));

        restore_ready(&driver, &lease2).await.unwrap();
        assert_eq!(driver.current(), Some(SRC_PINYIN));
        assert_eq!(driver.select_log(), vec![SRC_ABC.id, SRC_PINYIN.id]);
        assert_eq!(driver.live_handles(), 0);
    }

    #[tokio::test]
    async fn dropping_lease_or_restore_future_restores_exactly_once() {
        use super::macos_impl::LeaseCoordinator;
        use std::sync::Arc;

        // 1. Direct lease drop without calling `restore()`.
        let driver = FakeTisDriver::new(Some(SRC_PINYIN), Ok(SRC_ABC));
        let coordinator = Arc::new(LeaseCoordinator::new());
        let lease = acquire_ready(&driver, &coordinator).await.unwrap();
        drop(lease);
        assert_eq!(driver.drain_main(), 1);
        assert_eq!(driver.current(), Some(SRC_PINYIN));
        assert_eq!(driver.select_log(), vec![SRC_ABC.id, SRC_PINYIN.id]);
        assert_eq!(driver.live_handles(), 0);

        // 2. Dropping an in-flight `restore()` future after main-thread dispatch, then dropping lease.
        let lease = acquire_ready(&driver, &coordinator).await.unwrap();
        {
            let mut restore = Box::pin(lease.restore());
            assert!(futures_util::poll!(restore.as_mut()).is_pending());
        }
        drop(lease);
        assert_eq!(driver.drain_main(), 1);
        assert_eq!(driver.current(), Some(SRC_PINYIN));
        assert_eq!(driver.live_handles(), 0);

        // 3. Dropping an unpolled `restore()` future leaves the lease active until restore or drop.
        let lease = acquire_ready(&driver, &coordinator).await.unwrap();
        drop(lease.restore());
        assert_eq!(driver.pending_tasks(), 0);
        drop(lease);
        assert_eq!(driver.drain_main(), 1);
        assert_eq!(driver.current(), Some(SRC_PINYIN));
        assert_eq!(driver.live_handles(), 0);
    }

    #[tokio::test]
    async fn switch_restore_and_dispatch_failures_release_ownership_cleanly() {
        use super::macos_impl::{acquire_with_driver, LeaseCoordinator};
        use std::sync::Arc;

        let driver = FakeTisDriver::new(None, Ok(SRC_ABC));
        let coordinator = Arc::new(LeaseCoordinator::new());

        // Current source unavailable.
        assert_eq!(
            acquire_ready(&driver, &coordinator).await.err(),
            Some(super::TisError::CurrentSourceUnavailable)
        );
        driver.set_current(Some(SRC_PINYIN));

        // ASCII target missing / select failure.
        for expected in [
            super::TisError::AsciiSourceNotFound,
            super::TisError::SelectFailed(-50),
        ] {
            driver.set_ascii_target(Err(expected.clone()));
            assert_eq!(
                acquire_ready(&driver, &coordinator).await.err(),
                Some(expected)
            );
            assert_eq!(driver.current(), Some(SRC_PINYIN));
            assert!(driver.select_log().is_empty());
        }
        driver.set_ascii_target(Ok(SRC_ABC));

        // Dispatch failure on acquire.
        driver.set_dispatch_fail(true);
        assert!(matches!(
            acquire_with_driver(Arc::clone(&driver), Arc::clone(&coordinator)).await,
            Err(super::TisError::MainThreadDispatch(_))
        ));
        driver.set_dispatch_fail(false);

        // Restore failure returns error once, releases ownership, and makes second restore a no-op.
        let lease = acquire_ready(&driver, &coordinator).await.unwrap();
        driver.set_restore_error(Some(super::TisError::SelectFailed(-50)));
        assert_eq!(
            restore_ready(&driver, &lease).await,
            Err(super::TisError::SelectFailed(-50))
        );
        assert_eq!(lease.restore().await, Ok(()));
        drop(lease);
        driver.set_restore_error(None);
        driver.set_current(Some(SRC_PINYIN));

        // Dispatch failure on drop must not panic and must release ownership cleanly.
        let lease = acquire_ready(&driver, &coordinator).await.unwrap();
        driver.set_dispatch_fail(true);
        drop(lease);
        driver.set_dispatch_fail(false);
        driver.set_current(Some(SRC_PINYIN));

        // Reusing the same coordinator succeeds, proving none of the failures leaked ownership.
        let lease = acquire_ready(&driver, &coordinator).await.unwrap();
        restore_ready(&driver, &lease).await.unwrap();
        assert_eq!(driver.current(), Some(SRC_PINYIN));
        assert_eq!(driver.live_handles(), 0);
    }

    #[test]
    fn cooperative_cancel_stops_before_first_or_subsequent_subchunks() {
        use super::macos_impl::type_unicode_chunk_with_sender_and_cancel;
        use crate::types::MacosNewlineMode;
        use std::cell::Cell;

        let mut sent = Vec::new();
        let err = type_unicode_chunk_with_sender_and_cancel(
            "should not send",
            MacosNewlineMode::ShiftReturn,
            || true,
            |chunk, _| {
                sent.push(chunk.to_string());
                Ok(())
            },
        )
        .unwrap_err();
        assert!(matches!(err, TypeError::Cancelled));
        assert_eq!(err.typed_chars(), 0);
        assert!(sent.is_empty());

        let text = format!("{}tail_must_not_send", "a".repeat(20));
        let cancel = Cell::new(false);
        let mut sent_mid = Vec::new();
        let err = type_unicode_chunk_with_sender_and_cancel(
            &text,
            MacosNewlineMode::ShiftReturn,
            || cancel.get(),
            |chunk, _| {
                sent_mid.push(chunk.to_string());
                cancel.set(true);
                Ok(())
            },
        )
        .unwrap_err();
        assert_eq!(err.typed_chars(), 20);
        assert_eq!(sent_mid, vec!["a".repeat(20)]);
        assert!(matches!(
            err,
            TypeError::Partial { typed_chars: 20, ref source }
                if matches!(**source, TypeError::Cancelled)
        ));
    }

    #[test]
    fn type_error_partial_reports_typed_chars() {
        let err = TypeError::Partial {
            typed_chars: 2,
            source: Box::new(platform_error()),
        };

        assert_eq!(err.typed_chars(), 2);
    }

    #[test]
    fn plain_type_error_reports_zero_typed_chars() {
        assert_eq!(platform_error().typed_chars(), 0);
    }

    fn platform_error() -> TypeError {
        TypeError::EventAllocFailed
    }
}
