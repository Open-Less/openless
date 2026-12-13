use super::*;
use crate::host_document::{evaluate_gate, macos::*, GateInputs};
use block2::RcBlock;
use core_foundation::{
    array::CFArray,
    base::{CFEqual, CFRange, CFType, TCFType},
    boolean::CFBoolean,
    number::CFNumber,
    runloop::{kCFRunLoopDefaultMode, CFRunLoop, CFRunLoopSource},
    string::{CFString, CFStringGetCharacters, CFStringGetLength, CFStringRef},
};
use objc2::{
    msg_send,
    rc::{autoreleasepool, Retained},
    runtime::{AnyClass, AnyObject, Bool},
};
use std::{ffi::c_void, ptr, thread};

const AX_RANGE: i32 = 4;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXUIElementGetTypeID() -> usize;
    fn AXValueGetTypeID() -> usize;
    fn AXUIElementPerformAction(element: AxUiElementRef, action: CFStringRef) -> i32;
    fn AXUIElementIsAttributeSettable(
        element: AxUiElementRef,
        name: CFStringRef,
        out: *mut u8,
    ) -> i32;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventSourceCounterForEventType(state: i32, kind: u32) -> u32;
}

#[derive(Clone)]
pub(in crate::ask_window) struct FocusRecovery {
    pid: i32,
    space: u64,
    input: [u32; 6],
}

impl FocusRecovery {
    fn event_counts() -> [u32; 6] {
        [1, 3, 25, 10, 12, 22].map(|kind| unsafe { CGEventSourceCounterForEventType(1, kind) })
    }

    fn before_activation(pid: i32) -> Self {
        Self {
            pid,
            space: super::super::active_space_epoch(),
            input: Self::event_counts(),
        }
    }

    pub(in crate::ask_window) fn is_current(&self) -> bool {
        super::super::foreground_pid() == Some(self.pid as u32)
            && super::super::active_space_epoch() == self.space
            && Self::event_counts() == self.input
    }
}

#[link(name = "AppKit", kind = "framework")]
extern "C" {
    static NSWorkspaceDidActivateApplicationNotification: *const AnyObject;
    static NSWorkspaceApplicationKey: *const AnyObject;
}

const AX_UNSUPPORTED: i32 = -25205;
const AX_NO_VALUE: i32 = -25212;
const AX_MESSAGE_SECONDS: f32 = 0.065;
const FOCUS_NOTIFICATIONS: [&str; 2] = ["AXFocusedUIElementChanged", "AXFocusedWindowChanged"];

#[repr(C)]
struct CfWakeSourceContext {
    version: isize,
    info: *mut c_void,
    retain: *const c_void,
    release: *const c_void,
    copy_description: *const c_void,
    equal: *const c_void,
    hash: *const c_void,
    schedule: *const c_void,
    cancel: *const c_void,
    perform: extern "C" fn(*mut c_void),
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRunLoopGetCurrent() -> *mut c_void;
    fn CFRunLoopSourceCreate(
        allocator: *const c_void,
        order: isize,
        context: *mut CfWakeSourceContext,
    ) -> *mut c_void;
    fn CFRunLoopSourceSignal(source: *mut c_void);
    fn CFRunLoopAddSource(runloop: *mut c_void, source: *mut c_void, mode: *const c_void);
    fn CFRunLoopRemoveSource(runloop: *mut c_void, source: *mut c_void, mode: *const c_void);
    fn CFRunLoopWakeUp(runloop: *mut c_void);
    fn CFRunLoopStop(runloop: *mut c_void);
    fn CFRelease(value: *const c_void);
}

extern "C" fn wake_perform(_info: *mut c_void) {
    unsafe { CFRunLoopStop(CFRunLoopGetCurrent()) };
}

struct WakeTarget {
    runloop: *mut c_void,
    source: *mut c_void,
}
// SAFETY: CoreFoundation runloop wake/signal functions are thread-safe, and
// Platform::drop clears this slot under lock before removing/releasing source.
unsafe impl Send for WakeTarget {}

pub(super) struct WakeHandle {
    pending: AtomicBool,
    target: Mutex<Option<WakeTarget>>,
}

impl WakeHandle {
    pub(super) fn new() -> Self {
        Self {
            pending: AtomicBool::new(false),
            target: Mutex::new(None),
        }
    }

    pub(super) fn wake(&self) {
        self.pending.store(true, Ordering::Release);
        if let Ok(guard) = self.target.lock() {
            if let Some(target) = guard.as_ref() {
                unsafe {
                    CFRunLoopSourceSignal(target.source);
                    CFRunLoopWakeUp(target.runloop);
                }
            }
        }
    }

    pub(super) fn clear_pending(&self) {
        self.pending.store(false, Ordering::Release);
    }

    fn is_pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }

    fn attach(&self, runloop: *mut c_void, source: *mut c_void) {
        if let Ok(mut guard) = self.target.lock() {
            *guard = Some(WakeTarget { runloop, source });
        }
        if self.pending.load(Ordering::Acquire) {
            unsafe {
                CFRunLoopSourceSignal(source);
                CFRunLoopWakeUp(runloop);
            }
        }
    }

    fn detach(&self) {
        if let Ok(mut guard) = self.target.lock() {
            *guard = None;
        }
    }
}

pub(super) struct Platform {
    center: Retained<AnyObject>,
    token: Retained<AnyObject>,
    watch: Option<FocusWatch>,
    epoch: Arc<AtomicU64>,
    read_epoch: Arc<AtomicU64>,
    waker: Arc<WakeHandle>,
    wake_runloop: *mut c_void,
    wake_source: *mut c_void,
}

#[derive(Clone)]
pub(super) struct Identity {
    pid: i32,
    application: Retained<AnyObject>,
    ax_app: CFType,
    window: CFType,
    element: CFType,
    frozen: Option<crate::selection::SelectionInsertionTarget>,
    read_revision: u64,
}

struct FocusWatch {
    pid: i32,
    app: CFType,
    source: CFRunLoopSource,
    _observer: CFType,
    _context: Box<FocusContext>,
}

struct FocusContext {
    pid: i32,
    epoch: Arc<AtomicU64>,
    read_epoch: Arc<AtomicU64>,
}

unsafe extern "C" fn focus_changed(
    _: AxObserverRef,
    _: AxUiElementRef,
    _: *const c_void,
    context: *mut c_void,
) {
    let context = &*context.cast::<FocusContext>();
    // Reads reject background focus changes too. This is separate from the
    // existing writer/recovery epoch, whose semantics remain unchanged.
    crate::browser_scene::observation::transition(&context.read_epoch);
    if frontmost().is_some_and(|app| pid(&app) == context.pid) {
        context.epoch.fetch_add(1, Ordering::AcqRel);
    }
    CFRunLoopStop(CFRunLoopGetCurrent());
}

impl FocusWatch {
    fn new(pid: i32, epoch: Arc<AtomicU64>, read_epoch: Arc<AtomicU64>) -> Option<Self> {
        unsafe {
            let app = ax(AXUIElementCreateApplication(pid), pid)?;
            let mut observer = ptr::null_mut();
            if AXObserverCreate(pid, focus_changed, &mut observer) != 0 || observer.is_null() {
                return None;
            }
            let mut context = Box::new(FocusContext {
                pid,
                epoch,
                read_epoch,
            });
            let observer = CFType::wrap_under_create_rule(observer.cast());
            for name in FOCUS_NOTIFICATIONS {
                let name = CFString::new(name);
                if AXObserverAddNotification(
                    observer.as_CFTypeRef().cast_mut().cast(),
                    raw_ax(&app),
                    name.as_CFTypeRef(),
                    ptr::from_mut(&mut *context).cast(),
                ) != 0
                {
                    return None;
                }
            }
            let source = AXObserverGetRunLoopSource(observer.as_CFTypeRef().cast_mut().cast());
            if source.is_null() {
                return None;
            }
            let source = CFRunLoopSource::wrap_under_get_rule(source);
            CFRunLoop::get_current().add_source(&source, kCFRunLoopDefaultMode);
            Some(Self {
                pid,
                app,
                source,
                _observer: observer,
                _context: context,
            })
        }
    }
}

impl Drop for FocusWatch {
    fn drop(&mut self) {
        unsafe { CFRunLoop::get_current().remove_source(&self.source, kCFRunLoopDefaultMode) }
    }
}

fn workspace() -> Option<*mut AnyObject> {
    unsafe {
        let class = AnyClass::get("NSWorkspace")?;
        let workspace: *mut AnyObject = msg_send![class, sharedWorkspace];
        (!workspace.is_null()).then_some(workspace)
    }
}

fn frontmost() -> Option<Retained<AnyObject>> {
    unsafe { Retained::retain(msg_send![workspace()?, frontmostApplication]) }
}

fn pid(app: &AnyObject) -> i32 {
    unsafe { msg_send![app, processIdentifier] }
}

fn secure_input() -> bool {
    crate::unicode_keystroke::is_secure_input_enabled()
}

impl Platform {
    pub(super) fn new(epoch: Arc<AtomicU64>, waker: Arc<WakeHandle>) -> Option<Self> {
        autoreleasepool(|_| unsafe {
            let center: Retained<AnyObject> =
                Retained::retain(msg_send![workspace()?, notificationCenter])?;
            let external_epoch = epoch.clone();
            let read_epoch = Arc::new(AtomicU64::new(0));
            let external_reads = read_epoch.clone();
            let workspace_waker = waker.clone();
            let block = RcBlock::new(move |notification: *mut AnyObject| {
                let info: *mut AnyObject = msg_send![notification, userInfo];
                let app: *mut AnyObject = msg_send![info, objectForKey: NSWorkspaceApplicationKey];
                if app
                    .as_ref()
                    .is_none_or(|app| !crate::ask_window::native::own_process(pid(app) as u32))
                {
                    external_epoch.fetch_add(1, Ordering::AcqRel);
                    crate::browser_scene::observation::transition(&external_reads);
                    workspace_waker.wake();
                }
            });
            let token = Retained::retain(msg_send![
                &*center, addObserverForName: NSWorkspaceDidActivateApplicationNotification,
                object: ptr::null::<AnyObject>(), queue: ptr::null::<AnyObject>(), usingBlock: &*block
            ])?;
            let mut wake_ctx = CfWakeSourceContext {
                version: 0,
                info: ptr::null_mut(),
                retain: ptr::null(),
                release: ptr::null(),
                copy_description: ptr::null(),
                equal: ptr::null(),
                hash: ptr::null(),
                schedule: ptr::null(),
                cancel: ptr::null(),
                perform: wake_perform,
            };
            let wake_source = CFRunLoopSourceCreate(ptr::null(), 0, &mut wake_ctx);
            if wake_source.is_null() {
                let _: () = msg_send![&*center, removeObserver: &*token];
                return None;
            }
            let wake_runloop = CFRunLoopGetCurrent();
            CFRunLoopAddSource(
                wake_runloop,
                wake_source,
                kCFRunLoopDefaultMode.cast(),
            );
            waker.attach(wake_runloop, wake_source);
            Some(Self {
                center,
                token,
                watch: None,
                epoch,
                read_epoch,
                waker,
                wake_runloop,
                wake_source,
            })
        })
    }

    pub(super) fn wait_for_event(&mut self, waker: &WakeHandle, timeout: Duration) {
        if waker.is_pending() {
            return;
        }
        autoreleasepool(|_| unsafe {
            CFRunLoop::run_in_mode(kCFRunLoopDefaultMode, timeout, true);
        });
    }

    pub(super) fn poll(&mut self) {
        autoreleasepool(|_| unsafe {
            CFRunLoop::run_in_mode(kCFRunLoopDefaultMode, Duration::ZERO, false);
        });
    }

    pub(super) fn foreground(&self) -> Foreground<i32> {
        autoreleasepool(|_| match frontmost().map(|app| pid(&app)) {
            Some(pid) if crate::ask_window::native::own_process(pid as u32) => Foreground::Own,
            Some(pid) if pid > 0 => Foreground::External(pid),
            _ => Foreground::Unknown,
        })
    }

    pub(super) fn bind(&mut self, expected_pid: i32) -> Option<Identity> {
        if expected_pid <= 0 || crate::ask_window::native::own_process(expected_pid as u32) {
            return None;
        }
        autoreleasepool(|_| unsafe {
            if self
                .watch
                .as_ref()
                .is_some_and(|watch| watch.pid != expected_pid)
            {
                self.watch = None;
            }
            if secure_input() || !AXIsProcessTrusted() {
                return None;
            }
            let application = frontmost().filter(|app| pid(app) == expected_pid)?;
            let bundle_id = {
                let bundle: *const AnyObject = msg_send![&*application, bundleIdentifier];
                (!bundle.is_null())
                    .then(|| CFString::wrap_under_get_rule(bundle.cast()).to_string())
            };
            if evaluate_gate(&GateInputs {
                bundle_id,
                ..GateInputs::default()
            })
            .is_some()
            {
                return None;
            }
            if self.watch.is_none() {
                self.watch =
                    FocusWatch::new(expected_pid, self.epoch.clone(), self.read_epoch.clone());
            }
            let ax_app = match self.watch.as_ref() {
                Some(watch) => watch.app.clone(),
                None => ax(AXUIElementCreateApplication(expected_pid), expected_pid)?,
            };
            let read_revision = self.read_epoch.load(Ordering::Acquire);
            let window = element_attr(&ax_app, "AXFocusedWindow", expected_pid)?;
            let element = element_attr(&ax_app, "AXFocusedUIElement", expected_pid)?;
            Some(Identity {
                pid: expected_pid,
                application,
                ax_app,
                window,
                element,
                frozen: None,
                read_revision,
            })
        })
    }

    pub(super) fn capture(
        &self,
        identity: &Identity,
    ) -> Option<(ExternalSelection, Option<Baseline>)> {
        autoreleasepool(|_| {
            identity.verify()?;
            let snapshot = identity.selection()?;
            identity.verify()?;
            Some(snapshot)
        })
    }

    pub(super) fn capture_retained(
        &self,
        identity: &Identity,
    ) -> Option<(ExternalSelection, Option<Baseline>)> {
        autoreleasepool(|_| {
            identity.verify()?;
            let snapshot = identity.selection()?;
            identity.verify()?;
            Some(snapshot)
        })
    }

    pub(super) fn write(
        &self,
        identity: &Identity,
        baseline: &Baseline,
        operation: WriteOperation,
        text: &str,
        eligible: impl Fn() -> bool,
        recover: impl Fn(FocusRecovery),
        claim: impl FnOnce() -> Result<(), WriteOutcome>,
    ) -> WriteOutcome {
        autoreleasepool(|_| {
            let text_units: Vec<_> = text.encode_utf16().collect();
            let Some(expected) = baseline.expected(&text_units) else {
                return WriteOutcome::NotWritten;
            };
            if identity.verify_control().is_none()
                || document(&identity.element).as_ref() != Some(&baseline.document)
                || (matches!(operation, WriteOperation::Replace)
                    && (identity.verify().is_none()
                        || identity.baseline().as_ref() != Some(baseline)))
                || !matches!(self.foreground(), Foreground::Own | Foreground::External(_))
                || matches!(self.foreground(), Foreground::External(pid) if pid != identity.pid)
                || !eligible()
            {
                return WriteOutcome::NotWritten;
            }
            let proof = (self.foreground() == Foreground::Own)
                .then(|| FocusRecovery::before_activation(identity.pid));
            let fail = |outcome| {
                if let Some(proof) = proof.as_ref().filter(|proof| proof.is_current()) {
                    recover(proof.clone());
                }
                outcome
            };
            if !identity.restore_front()
                || !eligible()
                || (matches!(operation, WriteOperation::Insert)
                    && !identity.restore_caret(baseline))
                || identity.verify().is_none()
                || !settable(&identity.element)
                || identity.baseline().as_ref() != Some(baseline)
            {
                return fail(WriteOutcome::NotWritten);
            }
            let name = CFString::new("AXSelectedText");
            let value = CFString::new(text);
            if identity.verify().is_none()
                || self.foreground() != Foreground::External(identity.pid)
                || selected_range(&identity.element).as_ref() != Some(&baseline.selection)
                || secure_input()
                || !eligible()
            {
                return fail(WriteOutcome::NotWritten);
            }
            if let Err(outcome) = claim() {
                return fail(outcome);
            }
            let status = unsafe {
                AXUIElementSetAttributeValue(
                    raw_ax(&identity.element),
                    name.as_CFTypeRef(),
                    value.as_CFTypeRef(),
                )
            };
            if status == 0 && document(&identity.element).as_ref() == Some(&expected) {
                WriteOutcome::Written
            } else {
                fail(WriteOutcome::Unknown)
            }
        })
    }

    pub(super) fn read_revision(&self) -> u64 {
        self.read_epoch.load(Ordering::Acquire)
    }

    /// Called only for an explicitly authorized external invocation, never by
    /// passive focus polling or by later browser reads. The existing Ask
    /// identity must match the P4 original before any page enrichment occurs.
    pub(super) fn freeze_original(
        &self,
        identity: &mut Identity,
        current: &dyn Fn() -> bool,
    ) -> bool {
        identity.discard_browser();
        if !current() {
            return false;
        }
        let eligible_browser = crate::selection::bundle_id_for_pid(identity.pid)
            .and_then(|bundle| openless_core::app_style_routing::InputApp::macos(&bundle, None))
            .as_ref()
            .and_then(openless_core::input_scene::recognize)
            .and_then(|rule| rule.browser)
            .is_some_and(|browser| {
                browser != openless_core::input_scene::BrowserFamily::ChatGptEmbedded
            });
        if !eligible_browser || !current() {
            return false;
        }
        let frozen = crate::selection::capture_external_selection_target();
        if !current() {
            return false;
        }
        let accepted = crate::host_document::macos::with_frozen_target_read(&frozen, |lease| {
            if !current() {
                return Err("browserAuthorizationExpired".to_string());
            }
            let (control, window) = unsafe { lease.ax_objects() };
            if unsafe { CFEqual(control.cast(), identity.element.as_CFTypeRef()) } == 0
                || unsafe { CFEqual(window.cast(), identity.window.as_CFTypeRef()) } == 0
                || lease.process_id() != identity.pid
                || self.read_revision() != identity.read_revision
                || !current()
            {
                return Err("browserOriginalTargetChanged".to_string());
            }
            Ok(())
        })
        .is_ok();
        if !accepted || !current() {
            return false;
        }
        identity.frozen = Some(frozen);
        true
    }

    pub(super) fn browser_capture(
        &mut self,
        identity: &Identity,
        grant: openless_core::browser_scene::SceneAuthorization,
        current: &dyn Fn() -> bool,
    ) -> Option<(
        crate::browser_scene::macos::Enrichment,
        crate::browser_scene::macos::PageWatch,
    )> {
        let target = identity.frozen.as_ref()?;
        let revision = identity.read_revision;
        if !current()
            || self.watch.as_ref()?.pid != identity.pid
            || self.read_revision() != revision
            || self.foreground() != Foreground::External(identity.pid)
        {
            return None;
        }
        let first = crate::browser_scene::read_frozen(target, grant, || {
            current() && self.read_revision() == revision
        })?;
        let watch = crate::browser_scene::macos::PageWatch::new(
            identity.pid,
            &first,
            self.read_epoch.clone(),
        )?;
        self.poll();
        let snapshot = crate::browser_scene::read_frozen(target, grant, || {
            current() && self.read_revision() == revision
        })?;
        self.poll();
        (current() && self.read_revision() == revision && first.page_is_current(&snapshot))
            .then_some((snapshot, watch))
    }

    pub(super) fn browser_is_current(
        &self,
        identity: &Identity,
        snapshot: &crate::browser_scene::macos::Enrichment,
        grant: openless_core::browser_scene::SceneAuthorization,
        current: &dyn Fn() -> bool,
    ) -> bool {
        if !current()
            || self
                .watch
                .as_ref()
                .is_none_or(|watch| watch.pid != identity.pid)
            || self.read_revision() != identity.read_revision
            || secure_input()
            || !unsafe { AXIsProcessTrusted() }
        {
            return false;
        }
        let valid = match self.foreground() {
            // The intentional Ask activation never becomes the input target.
            // Only the already-bound page URL is revalidated; no background
            // input/value, siblings or other tabs are read.
            Foreground::Own => snapshot.original_page_is_current(),
            Foreground::External(pid) if pid == identity.pid => identity
                .frozen
                .as_ref()
                .and_then(|target| {
                    crate::browser_scene::read_frozen(target, grant, || {
                        current() && self.read_revision() == identity.read_revision
                    })
                })
                .is_some_and(|now| snapshot.page_is_current(&now)),
            _ => false,
        };
        current() && valid
    }
}

impl Drop for Platform {
    fn drop(&mut self) {
        self.waker.detach();
        unsafe {
            let _: () = msg_send![&*self.center, removeObserver: &*self.token];
            if !self.wake_source.is_null() {
                CFRunLoopRemoveSource(
                    self.wake_runloop,
                    self.wake_source,
                    kCFRunLoopDefaultMode.cast(),
                );
                CFRelease(self.wake_source.cast());
                self.wake_source = ptr::null_mut();
            }
        }
    }
}

impl Identity {
    pub(super) fn discard_browser(&mut self) {
        self.frozen = None;
    }
    pub(super) fn read_revision(&self) -> u64 {
        self.read_revision
    }
    pub(super) fn input_app(&self) -> Option<openless_core::app_style_routing::InputApp> {
        crate::selection::input_app_for_target(self.frozen.as_ref()?)
    }

    pub(super) fn pid(&self) -> u32 {
        self.pid as u32
    }

    /// Restore only the captured A control and collapsed UTF-16 range. A changed
    /// document is not rebased; B replacement never calls this method.
    fn restore_caret(&self, baseline: &Baseline) -> bool {
        if self.verify_control().is_none()
            || !baseline.selection.is_empty()
            || document(&self.element).as_ref() != Some(&baseline.document)
        {
            return false;
        }
        if self.verify().is_none() {
            let raise = CFString::new("AXRaise");
            let focused = CFString::new("AXFocused");
            unsafe {
                if AXUIElementPerformAction(raw_ax(&self.window), raise.as_concrete_TypeRef()) != 0
                    || AXUIElementSetAttributeValue(
                        raw_ax(&self.element),
                        focused.as_CFTypeRef(),
                        CFBoolean::true_value().as_CFTypeRef(),
                    ) != 0
                {
                    return false;
                }
            }
        }
        if self.verify().is_none() || document(&self.element).as_ref() != Some(&baseline.document) {
            return false;
        }
        if selected_range(&self.element).as_ref() != Some(&baseline.selection) {
            let range = CFRange {
                location: baseline.selection.start as isize,
                length: 0,
            };
            let name = CFString::new("AXSelectedTextRange");
            unsafe {
                let value = AXValueCreate(AX_RANGE, ptr::from_ref(&range).cast());
                if value.is_null() {
                    return false;
                }
                let value = CFType::wrap_under_create_rule(value);
                if AXUIElementSetAttributeValue(
                    raw_ax(&self.element),
                    name.as_CFTypeRef(),
                    value.as_CFTypeRef(),
                ) != 0
                {
                    return false;
                }
            }
        }
        self.verify().is_some() && self.baseline().as_ref() == Some(baseline)
    }

    fn verify_control(&self) -> Option<()> {
        if crate::ask_window::native::own_process(self.pid as u32) {
            return None;
        }
        let terminated: Bool = unsafe { msg_send![&*self.application, isTerminated] };
        if terminated.as_bool() || secure_input() || !unsafe { AXIsProcessTrusted() } {
            return None;
        }
        let role = attr(&self.element, "AXRole")
            .ok()?
            .downcast_into::<CFString>()?;
        if !matches!(role.to_string().as_str(), "AXTextField" | "AXTextArea") {
            return None;
        }
        let subrole = match attr(&self.element, "AXSubrole") {
            Ok(value) => Some(value.downcast_into::<CFString>()?.to_string()),
            Err(AX_UNSUPPORTED | AX_NO_VALUE) => None,
            Err(_) => return None,
        };
        if evaluate_gate(&GateInputs {
            subrole,
            ..GateInputs::default()
        })
        .is_some()
            || element_attr(&self.element, "AXWindow", self.pid)
                .or_else(|| element_attr(&self.element, "AXTopLevelUIElement", self.pid))?
                != self.window
        {
            return None;
        }
        Some(())
    }

    fn verify(&self) -> Option<()> {
        self.verify_control()?;
        (element_attr(&self.ax_app, "AXFocusedWindow", self.pid)? == self.window
            && element_attr(&self.ax_app, "AXFocusedUIElement", self.pid)? == self.element)
            .then_some(())
    }

    fn selection(&self) -> Option<(ExternalSelection, Option<Baseline>)> {
        let range = selected_range(&self.element);
        let exposed = string_units(
            attr(&self.element, "AXSelectedText").ok(),
            MAX_SELECTION_UTF16,
        );
        let exact = range.clone().and_then(|range| {
            let units = text_for_range(&self.element, range.clone(), MAX_SELECTION_UTF16)
                .or_else(|| exposed.clone().filter(|units| units.len() == range.len()))?;
            if exposed.as_ref().is_some_and(|text| text != &units)
                || selected_range(&self.element)? != range
            {
                return None;
            }
            Some((range, units))
        });
        if let Some((range, units)) = exact {
            let selection = selection_from_units(&units)?;
            let baseline = settable(&self.element)
                .then(|| self.baseline())
                .flatten()
                .filter(|baseline| baseline.selection == range && baseline.selected() == units);
            if selected_range(&self.element)? != range {
                return None;
            }
            return Some((selection, baseline));
        }
        if range.is_some() {
            return None;
        }
        let exposed = exposed.filter(|units| !units.is_empty())?;
        (string_units(
            attr(&self.element, "AXSelectedText").ok(),
            MAX_SELECTION_UTF16,
        )? == exposed)
            .then(|| selection_from_units(&exposed).map(|selection| (selection, None)))
            .flatten()
    }

    fn restore_front(&self) -> bool {
        if crate::ask_window::native::own_process(self.pid as u32) {
            return false;
        }
        let is_front = || frontmost().is_some_and(|app| pid(&app) == self.pid);
        if !is_front() {
            let activated: Bool =
                unsafe { msg_send![&*self.application, activateWithOptions: 2usize] };
            if !activated.as_bool() {
                return false;
            }
            for _ in 0..12 {
                if is_front() {
                    return true;
                }
                thread::sleep(Duration::from_millis(15));
            }
        }
        is_front()
    }

    fn baseline(&self) -> Option<Baseline> {
        let range = selected_range(&self.element)?;
        let document = document(&self.element)?;
        if selected_range(&self.element)? != range {
            return None;
        }
        Baseline::new(document, range)
    }
}

fn attr(element: &CFType, name: &str) -> Result<CFType, i32> {
    let name = CFString::new(name);
    let mut value = ptr::null();
    let status =
        unsafe { AXUIElementCopyAttributeValue(raw_ax(element), name.as_CFTypeRef(), &mut value) };
    if status != 0 {
        Err(status)
    } else if value.is_null() {
        Err(AX_NO_VALUE)
    } else {
        Ok(unsafe { CFType::wrap_under_create_rule(value) })
    }
}

unsafe fn ax(raw: AxUiElementRef, pid: i32) -> Option<CFType> {
    if raw.is_null() {
        return None;
    }
    validate_ax(CFType::wrap_under_create_rule(raw.cast()), pid)
}

fn raw_ax(value: &CFType) -> AxUiElementRef {
    value.as_CFTypeRef().cast_mut().cast()
}

fn validate_ax(value: CFType, expected_pid: i32) -> Option<CFType> {
    let mut pid = 0;
    let raw = raw_ax(&value);
    unsafe {
        (value.type_of() == AXUIElementGetTypeID()
            && AXUIElementGetPid(raw, &mut pid) == 0
            && pid == expected_pid
            && AXUIElementSetMessagingTimeout(raw, AX_MESSAGE_SECONDS) == 0)
            .then_some(value)
    }
}

fn element_attr(element: &CFType, name: &str, pid: i32) -> Option<CFType> {
    validate_ax(attr(element, name).ok()?, pid)
}

fn get_range(value: &CFType) -> Option<Range<usize>> {
    let mut raw = CFRange {
        location: 0,
        length: 0,
    };
    unsafe {
        if value.type_of() != AXValueGetTypeID()
            || AXValueGetValue(
                value.as_CFTypeRef(),
                AX_RANGE,
                ptr::from_mut(&mut raw).cast(),
            ) == 0
        {
            return None;
        }
    }
    let start = usize::try_from(raw.location).ok()?;
    let len = usize::try_from(raw.length).ok()?;
    Some(start..start.checked_add(len)?)
}

fn selected_range(element: &CFType) -> Option<Range<usize>> {
    let range = get_range(&attr(element, "AXSelectedTextRange").ok()?)?;
    match attr(element, "AXSelectedTextRanges") {
        Ok(value) => {
            let ranges = value.downcast_into::<CFArray>()?;
            let first = *ranges.get(0)?;
            if ranges.len() != 1 || first.is_null() {
                return None;
            }
            let first = unsafe { CFType::wrap_under_get_rule(first) };
            if get_range(&first)? != range {
                return None;
            }
        }
        Err(AX_UNSUPPORTED | AX_NO_VALUE) => {}
        Err(_) => return None,
    }
    Some(range)
}

fn settable(element: &CFType) -> bool {
    let name = CFString::new("AXSelectedText");
    let mut settable = 0;
    unsafe {
        AXUIElementIsAttributeSettable(raw_ax(element), name.as_concrete_TypeRef(), &mut settable)
            == 0
            && settable != 0
    }
}

fn document(element: &CFType) -> Option<Vec<u16>> {
    let count = attr(element, "AXNumberOfCharacters")
        .ok()
        .and_then(|value| value.downcast_into::<CFNumber>())
        .and_then(|value| value.to_i64())
        .and_then(|count| usize::try_from(count).ok());
    count
        .and_then(|count| text_for_range(element, 0..count, MAX_DOCUMENT_UTF16))
        .or_else(|| {
            string_units(attr(element, "AXValue").ok(), MAX_DOCUMENT_UTF16)
                .filter(|units| count.is_none_or(|count| count == units.len()))
        })
}

fn string_units(value: Option<CFType>, cap: usize) -> Option<Vec<u16>> {
    let value = value?.downcast_into::<CFString>()?;
    let string = value.as_concrete_TypeRef();
    let len = unsafe { CFStringGetLength(string) };
    let length = usize::try_from(len).ok()?;
    if length > cap {
        return None;
    }
    let mut units = vec![0; length];
    unsafe {
        if length > 0 {
            CFStringGetCharacters(
                string,
                CFRange {
                    location: 0,
                    length: len,
                },
                units.as_mut_ptr(),
            );
        }
    }
    Some(units)
}

fn text_for_range(element: &CFType, range: Range<usize>, cap: usize) -> Option<Vec<u16>> {
    if range.len() > cap {
        return None;
    }
    if range.is_empty() {
        return Some(Vec::new());
    }
    let raw = CFRange {
        location: isize::try_from(range.start).ok()?,
        length: isize::try_from(range.len()).ok()?,
    };
    let name = CFString::new("AXStringForRange");
    unsafe {
        let parameter = AXValueCreate(AX_RANGE, ptr::from_ref(&raw).cast());
        if parameter.is_null() {
            return None;
        }
        let parameter = CFType::wrap_under_create_rule(parameter);
        let mut value = ptr::null();
        let status = AXUIElementCopyParameterizedAttributeValue(
            raw_ax(element),
            name.as_CFTypeRef(),
            parameter.as_CFTypeRef(),
            &mut value,
        );
        if status != 0 || value.is_null() {
            return None;
        }
        let string = CFType::wrap_under_create_rule(value).downcast_into::<CFString>()?;
        let string = string.as_concrete_TypeRef();
        if CFStringGetLength(string) != raw.length {
            return None;
        }
        let mut units = vec![0; range.len()];
        CFStringGetCharacters(
            string,
            CFRange {
                location: 0,
                length: raw.length,
            },
            units.as_mut_ptr(),
        );
        Some(units)
    }
}
