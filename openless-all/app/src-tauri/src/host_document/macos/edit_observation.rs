//! macOS Accessibility manual edit watcher (restored from pre-P6 48aed29d~1).
use super::*;

/// How long a caret notification must trail the last text change to count as
/// "the user actually moved the caret away".
///
/// The two notifications arrive as a **pair**: one keystroke yields
/// `AXValueChanged` then `AXSelectedTextChanged` a few milliseconds apart.
/// Without this threshold the second one is misread as "caret moved away",
/// so every keystroke triggers a verdict that rejects all intermediate
/// states — on real hardware this meant nothing was ever learned.
const CARET_MOVE_QUIET: Duration = Duration::from_millis(300);

/// **Fallback** criterion for "this edit is finished": how long without
/// activity before forcing a verdict. The primary criterion is semantic —
/// the caret leaving this spot (see `value_changed_shim`).
const EDIT_SETTLE_TIMEOUT: Duration = Duration::from_secs(5);

/// How long to wait for our own inserted text to land before anchoring the
/// baseline to the current document state.
const BASELINE_ANCHOR_TIMEOUT: Duration = Duration::from_millis(1500);

/// Largest document the observer will watch (UTF-16 code units).
const EDIT_WATCH_MAX_UTF16: usize = 20_000;

/// Retained as a no-op hook for the macOS event tap caller.
pub(crate) fn record_key(_code: i64, _flags: u64, _hardware: bool) {}

/// All state held by the watch thread. The callback receives it via `refcon`.
struct WatchContext {
    element: SendableElement,
    stop: Arc<AtomicBool>,
    baseline: std::cell::RefCell<String>,
    anchored: std::cell::Cell<bool>,
    armed_at: Instant,
    typed_text: String,
    on_edit: Box<dyn Fn(EditPair) -> bool + Send + Sync>,
    reports: std::cell::Cell<u64>,
    last_text: std::cell::RefCell<String>,
    last_value_change: std::cell::Cell<Option<Instant>>,
    pending_since: std::cell::Cell<Option<Instant>>,
    notifications: std::cell::Cell<u64>,
}

/// `AXValueChanged` / `AXSelectedTextChanged` callback shim.
unsafe extern "C" fn value_changed_shim(
    _observer: AxObserverRef,
    _element: AxUiElementRef,
    notification: CFStringRef,
    refcon: *mut c_void,
) {
    if refcon.is_null() {
        return;
    }
    let ctx = &*(refcon as *const WatchContext);
    ctx.notifications.set(ctx.notifications.get() + 1);
    if ctx.stop.load(Ordering::Relaxed) {
        return;
    }
    let Some(current) = copy_string_attr(ctx.element.as_ref(), b"AXValue\0") else {
        log::debug!("[cursor-context] notified but AXValue is unreadable");
        return;
    };
    // Phase 1: wait for our own inserted text to land, then anchor the baseline.
    if !ctx.anchored.get() {
        let inserted = current.contains(&ctx.typed_text);
        if inserted || ctx.armed_at.elapsed() >= BASELINE_ANCHOR_TIMEOUT {
            log::debug!(
                "[cursor-context] baseline anchored at {} chars ({})",
                current.chars().count(),
                if inserted {
                    "insertion landed"
                } else {
                    "timeout"
                }
            );
            *ctx.last_text.borrow_mut() = current.clone();
            *ctx.baseline.borrow_mut() = current;
            ctx.anchored.set(true);
        }
        return;
    }

    // Phase 2: separate "typing" from "caret moved away" — record only, analyze at the boundary.
    if *ctx.last_text.borrow() != current {
        *ctx.last_text.borrow_mut() = current;
        ctx.last_value_change.set(Some(Instant::now()));
        ctx.pending_since.set(Some(Instant::now()));
        return;
    }

    if !is_caret_notification(notification) || ctx.pending_since.get().is_none() {
        return;
    }
    let quiet = ctx
        .last_value_change
        .get()
        .is_none_or(|t| t.elapsed() >= CARET_MOVE_QUIET);
    if !quiet {
        return;
    }
    log::debug!("[cursor-context] caret moved away; settling the pending edit");
    settle_pending_edit(ctx, true);
}

unsafe fn is_caret_notification(notification: CFStringRef) -> bool {
    cfstring_to_rust(notification).as_deref() == Some("AXSelectedTextChanged")
}

unsafe fn settle_pending_edit(ctx: &WatchContext, force: bool) {
    let Some(since) = ctx.pending_since.get() else {
        return;
    };
    if !force && since.elapsed() < EDIT_SETTLE_TIMEOUT {
        return;
    }
    ctx.pending_since.set(None);

    let Some(current) = copy_string_attr(ctx.element.as_ref(), b"AXValue\0") else {
        return;
    };
    let baseline = ctx.baseline.borrow().clone();
    let Some(edit) = minimal_edit(&baseline, &current) else {
        log::debug!(
            "[cursor-context] settled but no minimal edit (baseline={} chars, current={} chars)",
            baseline.chars().count(),
            current.chars().count()
        );
        return;
    };
    // Keep the old baseline on rejection so delete-then-type merges into one replacement.
    if !(ctx.on_edit)(edit) {
        return;
    }
    *ctx.baseline.borrow_mut() = current;
    ctx.reports.set(ctx.reports.get() + 1);
}

pub(crate) fn spawn(
    typed_text: String,
    lifetime: Duration,
    on_edit: Box<dyn Fn(EditPair) -> bool + Send + Sync>,
) -> Option<Arc<AtomicBool>> {
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let spawn_result = std::thread::Builder::new()
        .name("openless-cursor-edit-watch".into())
        .spawn(move || {
            let Some((element, baseline, pid)) = grab_focused_element() else {
                return;
            };
            let baseline_utf16 = baseline.encode_utf16().count();
            if baseline_utf16 > EDIT_WATCH_MAX_UTF16 {
                log::info!(
                    "[cursor-context] edit watch skipped: AXValue is {baseline_utf16} UTF-16 units (limit {EDIT_WATCH_MAX_UTF16})"
                );
                return;
            }
            let (_, bundle_id) = crate::selection::current_front_app_parts();
            let baseline_for_last_text = baseline.clone();
            run_edit_watch_loop(
                WatchContext {
                    element,
                    stop: Arc::clone(&thread_stop),
                    anchored: std::cell::Cell::new(baseline.contains(&typed_text)),
                    baseline: std::cell::RefCell::new(baseline),
                    armed_at: Instant::now(),
                    last_text: std::cell::RefCell::new(baseline_for_last_text),
                    last_value_change: std::cell::Cell::new(None),
                    pending_since: std::cell::Cell::new(None),
                    typed_text,
                    on_edit,
                    reports: std::cell::Cell::new(0),
                    notifications: std::cell::Cell::new(0),
                },
                pid,
                bundle_id,
                thread_stop,
                lifetime,
            );
        });

    if let Err(err) = spawn_result {
        log::warn!("[cursor-context] spawn edit watch thread failed: {err}");
        return None;
    }
    Some(stop)
}

fn grab_focused_element() -> Option<(SendableElement, String, i32)> {
    let (_, bundle_id) = crate::selection::current_front_app_parts();
    let gate = GateInputs {
        secure_input: crate::unicode_keystroke::is_secure_input_enabled(),
        bundle_id,
        role: None,
        subrole: None,
    };

    unsafe {
        let focused = match focused_element_passing_the_gate(gate) {
            GatedElement::Ready(el) => el,
            GatedElement::Blocked(reason) => {
                log::info!("[cursor-context] edit watch blocked: {reason:?}");
                return None;
            }
            GatedElement::Unavailable(why) => {
                log::info!("[cursor-context] edit watch skipped: {why}");
                return None;
            }
        };

        match classify_document_length(
            copy_index_attr(focused, b"AXNumberOfCharacters\0"),
            EDIT_WATCH_MAX_UTF16,
        ) {
            DocumentLength::Unknown => {
                log::info!(
                    "[cursor-context] edit watch skipped: AXNumberOfCharacters unavailable; refusing an unbounded AXValue read"
                );
                CFRelease(focused as CFTypeRef);
                return None;
            }
            DocumentLength::OverLimit(total) => {
                log::info!(
                    "[cursor-context] edit watch skipped: document is {total} UTF-16 units (limit {EDIT_WATCH_MAX_UTF16})"
                );
                CFRelease(focused as CFTypeRef);
                return None;
            }
            DocumentLength::WithinLimit(_) => {}
        }

        let baseline = copy_string_attr(focused, b"AXValue\0");
        let mut pid: i32 = 0;
        let pid_err = AXUIElementGetPid(focused, &mut pid);
        let element = SendableElement::retained(focused);
        CFRelease(focused as CFTypeRef);

        let Some(baseline) = baseline else {
            log::info!("[cursor-context] edit watch skipped: focused element has no AXValue");
            return None;
        };
        if pid_err != AX_ERROR_SUCCESS || pid <= 0 {
            log::info!("[cursor-context] edit watch skipped: AXUIElementGetPid failed");
            return None;
        }
        Some((element, baseline, pid))
    }
}

fn run_edit_watch_loop(
    ctx: WatchContext,
    pid: i32,
    bundle_id: Option<String>,
    stop: Arc<AtomicBool>,
    lifetime: Duration,
) {
    unsafe {
        let mut observer: AxObserverRef = std::ptr::null_mut();
        let err = AXObserverCreate(pid, value_changed_shim, &mut observer);
        if err != AX_ERROR_SUCCESS || observer.is_null() {
            log::warn!("[cursor-context] AXObserverCreate failed: AXError={err}");
            return;
        }
        let mut registered: Vec<(CFStringRef, &str)> = Vec::new();
        for name in [&b"AXValueChanged\0"[..], &b"AXSelectedTextChanged\0"[..]] {
            let Some(notification) = cfstring_from_static(name) else {
                continue;
            };
            let add_err = AXObserverAddNotification(
                observer,
                ctx.element.as_ref(),
                notification,
                &ctx as *const _ as *mut c_void,
            );
            let label = std::str::from_utf8(&name[..name.len() - 1]).unwrap_or("?");
            if add_err == AX_ERROR_SUCCESS {
                registered.push((notification, label));
            } else {
                log::info!(
                    "[cursor-context] {label} not registered: AXError={add_err} (app does not emit it)"
                );
                CFRelease(notification);
            }
        }
        if registered.is_empty() {
            log::info!(
                "[cursor-context] no usable AX notification on this element; edit watch off"
            );
            CFRelease(observer as CFTypeRef);
            return;
        }

        let source = CFRunLoopSource::wrap_under_get_rule(AXObserverGetRunLoopSource(observer));
        let runloop = CFRunLoop::get_current();
        let mode = kCFRunLoopDefaultMode;
        runloop.add_source(&source, mode);
        log::info!(
            "[cursor-context] edit watch armed (pid={pid} bundle={bundle_id:?} notifications=[{}])",
            registered
                .iter()
                .map(|(_, l)| *l)
                .collect::<Vec<_>>()
                .join(", ")
        );

        let started = Instant::now();
        let mut end_reason = "disarmed";
        loop {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            if started.elapsed() >= lifetime {
                end_reason = "timeout";
                break;
            }
            let (_, current_bundle) = crate::selection::current_front_app_parts();
            if current_bundle != bundle_id {
                end_reason = "front app changed";
                break;
            }
            let result = CFRunLoop::run_in_mode(mode, Duration::from_secs(1), false);
            if stop.load(Ordering::Relaxed) {
                break;
            }
            settle_pending_edit(&ctx, false);
            if matches!(result, CFRunLoopRunResult::Finished) {
                end_reason = "focused element gone";
                break;
            }
        }

        if !stop.load(Ordering::Relaxed) {
            settle_pending_edit(&ctx, true);
        }

        runloop.remove_source(&source, mode);
        for (notification, label) in registered {
            let remove_err =
                AXObserverRemoveNotification(observer, ctx.element.as_ref(), notification);
            if remove_err != AX_ERROR_SUCCESS {
                log::warn!(
                    "[cursor-context] remove {label} failed: AXError={remove_err} (element gone?)"
                );
            }
            CFRelease(notification);
        }
        CFRelease(observer as CFTypeRef);
        log::info!(
            "[cursor-context] edit watch disarmed after {}ms ({end_reason}, {} notifications, {} edits)",
            started.elapsed().as_millis(),
            ctx.notifications.get(),
            ctx.reports.get()
        );
        drop(ctx);
    }
}
