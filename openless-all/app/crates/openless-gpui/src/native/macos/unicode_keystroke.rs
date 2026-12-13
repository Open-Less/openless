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
}

impl TypeError {
    pub fn typed_chars(&self) -> usize {
        match self {
            TypeError::Partial { typed_chars, .. } => *typed_chars,
            _ => 0,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum TisError {
    #[error("dispatch to main thread failed: {0}")]
    MainThreadDispatch(String),
    #[error("TISCopyInputSourceForLanguage(\"en\") returned null — ABC source not installed?")]
    AbcSourceNotFound,
    #[error("TISSelectInputSource failed: OSStatus={0}")]
    SelectFailed(i32),
}

// ═══════════════════════════════════════════════════════════════════════════
// macOS implementation
// ═══════════════════════════════════════════════════════════════════════════

mod macos_impl {
    use super::{TisError, TypeError};
    use crate::types::MacosNewlineMode;
    use std::ffi::c_void;
    use std::time::Duration;

    const INTER_KEYSTROKE_DELAY: Duration = Duration::from_millis(1);

    /// How a single char is sent when typing text character by character.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum MacKeystroke {
        /// Newline: send a real Shift+Return keystroke (soft newline in chat boxes).
        ShiftReturn,
        /// Newline: send Unicode U+000A (soft newline as Ctrl+J in terminals/TUIs).
        LineFeed,
        /// Newline: send a real Return keystroke (equals "send" in chat boxes).
        Return,
        /// CR: send nothing. In `\r\n` it is only a prefix of `\n`; sending it
        /// would produce two newlines, and LLM output never uses the old Mac
        /// "bare `\r` means newline" format. Swallowing is the safest choice
        /// and keeps `\r` / `\n` split across delta boundaries from each
        /// adding an extra newline.
        Swallow,
        /// Regular character: `CGEventKeyboardSetUnicodeString`.
        Unicode,
    }

    /// **Newlines must go through real keystrokes, not plain Unicode chars.**
    ///
    /// macOS text input treats U+000A as Return — in chat boxes like
    /// WeChat / Slack / Telegram that equals "send". A two-paragraph text with
    /// a blank line once had its first half sent out by the first `\n`, leaving
    /// the rest in the input box.
    ///
    /// Default is Shift+Return: a soft newline in chat boxes and a plain
    /// newline in editors / terminals / web textareas — correct in both.
    /// Windows reached the same conclusion earlier (see
    /// `WindowsSendInputNewlineMode::ShiftEnter`; the settings copy says "pick
    /// this for chat boxes").
    ///
    /// Users can switch to `Return` in settings: style packs in the market
    /// split a passage into multiple messages via newlines, which needs a real
    /// Return.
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

    /// Token for the previously active input source. Held as a raw pointer in a
    /// usize; all dereferences happen on the main thread via
    /// `restore_input_source`. `Send + Sync` implemented manually.
    pub struct PreviousInputSource {
        raw: usize,
    }
    unsafe impl Send for PreviousInputSource {}
    unsafe impl Sync for PreviousInputSource {}

    pub fn type_unicode_chunk(text: &str) -> Result<usize, TypeError> {
        type_unicode_chunk_with_options(text, MacosNewlineMode::default())
    }

    pub fn type_unicode_chunk_with_options(
        text: &str,
        newline_mode: MacosNewlineMode,
    ) -> Result<usize, TypeError> {
        if text.is_empty() {
            return Ok(0);
        }
        if is_secure_input_enabled() {
            return Err(TypeError::SecureInputActive);
        }
        // Per-batch re-assertion of the ASCII input source (streaming only).
        // Activating the target app / field can make macOS re-apply that
        // document's own input source ("Automatically switch to a document's
        // input source"), silently undoing the session-start `switch_to_ascii`.
        run_ascii_guard();
        type_unicode_chunk_with_sender(text, newline_mode, |chunk, kind| match kind {
            MacKeystroke::ShiftReturn => send_shift_return(),
            MacKeystroke::LineFeed => send_line_feed(),
            MacKeystroke::Return => send_return(),
            MacKeystroke::Swallow => Ok(()),
            MacKeystroke::Unicode => send_unicode_text(chunk),
        })
    }

    pub(super) fn type_unicode_chunk_with_sender(
        text: &str,
        newline_mode: MacosNewlineMode,
        mut send: impl FnMut(&str, MacKeystroke) -> Result<(), TypeError>,
    ) -> Result<usize, TypeError> {
        let mut typed_chars = 0;
        let mut remaining = text;
        while let Some(ch) = remaining.chars().next() {
            let kind = classify_mac_keystroke(ch, newline_mode);
            let mut end = ch.len_utf8();
            if kind == MacKeystroke::Unicode {
                let run_end = remaining.find(['\r', '\n']).unwrap_or(remaining.len());
                let run = &remaining[..run_end];
                let mut units = 0;
                end = 0;
                for ch in run.chars() {
                    if units + ch.len_utf16() > MAX_UNICODE_EVENT_UNITS {
                        break;
                    }
                    units += ch.len_utf16();
                    end += ch.len_utf8();
                }
                // Do not leave a lone space event at a chunk boundary. WebKit
                // asynchronously checks such events for double-space → period,
                // which can overtake later text and replace unrelated characters.
                if &run[end..] == " " {
                    let last = run[..end]
                        .chars()
                        .next_back()
                        .expect("nonempty Unicode chunk");
                    end -= last.len_utf8();
                }
            }
            let chunk = &remaining[..end];
            if let Err(e) = send(chunk, kind) {
                return Err(partial_or_original(typed_chars, e));
            }
            // Count source Unicode scalars, including swallowed CRs, not UTF-16
            // units or posted events. Preserve the exact prefix on failure.
            typed_chars += chunk.chars().count();
            remaining = &remaining[end..];
            // An unavoidable single space (e.g. a final trailing space) needs
            // time for the text system's async substitution check to settle.
            std::thread::sleep(if chunk == " " {
                Duration::from_millis(25)
            } else {
                INTER_KEYSTROKE_DELAY
            });
        }
        Ok(typed_chars)
    }

    // CGEvent's Unicode payload is effectively limited to 20 UTF-16 units.
    // Longer strings are silently truncated by some native text clients.
    const MAX_UNICODE_EVENT_UNITS: usize = 20;

    /// Process-wide hook installed by the streaming session after it switched
    /// to ABC; `None` outside streaming so one-shot typing is unaffected.
    static ASCII_GUARD: parking_lot::Mutex<Option<std::sync::Arc<dyn Fn() + Send + Sync>>> =
        parking_lot::Mutex::new(None);

    pub(super) fn run_ascii_guard() {
        let guard = ASCII_GUARD.lock().clone();
        if let Some(guard) = guard {
            guard();
        }
    }

    /// Install (`Some`) or remove (`None`) the per-batch ASCII input source
    /// guard. Pair with `switch_to_ascii` / `restore_input_source`.
    pub fn set_streaming_ascii_guard(enabled: bool) {
        install_guard(enabled.then(|| {
            std::sync::Arc::new(ensure_ascii_blocking) as std::sync::Arc<dyn Fn() + Send + Sync>
        }));
    }

    pub(super) fn install_guard(guard: Option<std::sync::Arc<dyn Fn() + Send + Sync>>) {
        *ASCII_GUARD.lock() = guard;
    }

    /// Runs the check on the main thread (TIS requirement) and waits briefly.
    /// Never blocks typing for long and never fails the write: a timeout only
    /// skips the guard for this batch.
    fn on_main(work: impl FnOnce() + Send + 'static) {
        if unsafe { libc::pthread_main_np() } != 0 {
            work();
        } else {
            dispatch2::DispatchQueue::main().exec_async(work);
        }
    }

    fn ensure_ascii_blocking() {
        let (tx, rx) = std::sync::mpsc::channel();
        on_main(move || {
            let _ = tx.send(unsafe { ensure_ascii_on_main() });
        });
        if let Ok(true) = rx.recv_timeout(Duration::from_millis(250)) {
            // Give the target app's text-input context a moment to adopt the
            // new source before the next keystroke arrives.
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    /// Returns true when the current source was not ASCII-capable and ABC was
    /// re-selected.
    unsafe fn ensure_ascii_on_main() -> bool {
        let current = TISCopyCurrentKeyboardInputSource();
        if current.is_null() {
            return false;
        }
        let ascii = {
            let value = TISGetInputSourceProperty(current, kTISPropertyInputSourceIsASCIICapable);
            !value.is_null() && CFBooleanGetValue(value) != 0
        };
        CFRelease(current as _);
        if ascii {
            return false;
        }
        match switch_to_ascii_on_main() {
            Ok(prev) => {
                if let Some(p) = prev {
                    CFRelease(p.raw as *const _);
                }
                log::warn!(
                    "[unicode-keystroke] input source drifted off ASCII during streaming; re-selected ABC"
                );
                true
            }
            Err(error) => {
                log::warn!("[unicode-keystroke] ASCII input source re-select failed: {error}");
                false
            }
        }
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
        // Deliver a short text run atomically rather than simulated individual
        // typing. This keeps list indentation literal and avoids macOS smart
        // punctuation racing later characters in WebKit-based input controls.
        post_key_event(0, 0, Some(&buf[..len]))
    }

    /// Sends one Shift+Return. Uses the real Return virtual keycode
    /// (`kVK_Return`) instead of U+000A; see [`classify_mac_keystroke`].
    fn send_shift_return() -> Result<(), TypeError> {
        post_key_event(KEY_RETURN, KCG_EVENT_FLAG_MASK_SHIFT, None)
    }

    fn send_line_feed() -> Result<(), TypeError> {
        send_unicode_text("\n")
    }

    /// Sends one Return with no modifiers. This equals "send" in chat boxes —
    /// only reached when the user explicitly picked
    /// [`MacosNewlineMode::Return`] in settings.
    fn send_return() -> Result<(), TypeError> {
        post_key_event(KEY_RETURN, 0, None)
    }

    /// Constructs and posts a down/up keyboard event pair; owns all CF resource
    /// release.
    ///
    /// When `unicode` is `Some`, the payload supplies the text. Clients that
    /// ignore it may still interpret the physical key; the session therefore
    /// selects an ASCII input source. With `None`, press the physical key.
    fn post_key_event(
        virtual_key: CGKeyCode,
        flags: CGEventFlags,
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

    /// Whether Secure Event Input is on (password fields, sudo prompts,
    /// 1Password, ... enable it).
    ///
    /// The write path uses it to decide "would synthetic keystrokes be silently
    /// dropped"; `host_document` uses it as the first hard gate before reading —
    /// when this signal is on, credentials are being typed on screen and
    /// nothing may be read.
    pub fn is_secure_input_enabled() -> bool {
        unsafe { IsSecureEventInputEnabled() != 0 }
    }

    pub async fn switch_to_ascii() -> Result<Option<PreviousInputSource>, TisError> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        on_main(move || {
            let result = unsafe { switch_to_ascii_on_main() };
            let _ = tx.send(result);
        });
        rx.await
            .map_err(|e| TisError::MainThreadDispatch(e.to_string()))?
    }

    unsafe fn switch_to_ascii_on_main() -> Result<Option<PreviousInputSource>, TisError> {
        let prev = TISCopyCurrentKeyboardInputSource();
        let prev_token = if prev.is_null() {
            None
        } else {
            Some(PreviousInputSource { raw: prev as usize })
        };
        let lang_bytes = b"en\0";
        let lang = CFStringCreateWithCString(
            std::ptr::null(),
            lang_bytes.as_ptr() as *const i8,
            K_CF_STRING_ENCODING_ASCII,
        );
        if lang.is_null() {
            if let Some(p) = prev_token {
                CFRelease(p.raw as *const _);
            }
            return Err(TisError::AbcSourceNotFound);
        }
        let abc = TISCopyInputSourceForLanguage(lang);
        CFRelease(lang as _);
        if abc.is_null() {
            if let Some(p) = prev_token {
                CFRelease(p.raw as *const _);
            }
            return Err(TisError::AbcSourceNotFound);
        }
        let status = TISSelectInputSource(abc);
        CFRelease(abc as _);
        if status != 0 {
            if let Some(p) = prev_token {
                CFRelease(p.raw as *const _);
            }
            return Err(TisError::SelectFailed(status));
        }
        Ok(prev_token)
    }

    pub async fn restore_input_source(prev: Option<PreviousInputSource>) -> Result<(), TisError> {
        let Some(prev) = prev else {
            return Ok(());
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        on_main(move || {
            let result = unsafe { restore_input_source_on_main(prev) };
            let _ = tx.send(result);
        });
        rx.await
            .map_err(|e| TisError::MainThreadDispatch(e.to_string()))?
    }

    unsafe fn restore_input_source_on_main(prev: PreviousInputSource) -> Result<(), TisError> {
        let raw = prev.raw as *mut c_void;
        let status = TISSelectInputSource(raw);
        CFRelease(raw as _);
        if status != 0 {
            return Err(TisError::SelectFailed(status));
        }
        Ok(())
    }

    // ─── FFI ───
    type CGEventTapLocation = u32;
    type CGEventSourceStateID = i32;
    type CGKeyCode = u16;
    type CGEventFlags = u64;
    type CFStringEncoding = u32;
    type CFAllocatorRef = *const c_void;
    type CFStringRef = *const c_void;
    type TISInputSourceRef = *mut c_void;

    const KCG_HID_EVENT_TAP: CGEventTapLocation = 0;
    const KCG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE: CGEventSourceStateID = 1;
    const K_CF_STRING_ENCODING_ASCII: CFStringEncoding = 0x0600;
    const KCG_EVENT_FLAG_MASK_SHIFT: CGEventFlags = 0x00020000;
    /// Virtual keycode of Return on a US/ANSI keyboard (`kVK_Return`).
    const KEY_RETURN: CGKeyCode = 36;

    #[repr(C)]
    struct OpaqueCGEvent(c_void);
    type CGEventRef = *mut OpaqueCGEvent;
    #[repr(C)]
    struct OpaqueCGEventSource(c_void);
    type CGEventSourceRef = *mut OpaqueCGEventSource;

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventSourceCreate(state_id: CGEventSourceStateID) -> CGEventSourceRef;
        fn CGEventCreateKeyboardEvent(
            source: CGEventSourceRef,
            virtual_key: CGKeyCode,
            key_down: bool,
        ) -> CGEventRef;
        fn CGEventSetFlags(event: CGEventRef, flags: CGEventFlags);
        fn CGEventKeyboardSetUnicodeString(
            event: CGEventRef,
            string_length: usize,
            unicode_string: *const u16,
        );
        fn CGEventPost(tap: CGEventTapLocation, event: CGEventRef);
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(cf: *const c_void);
        fn CFBooleanGetValue(boolean: *const c_void) -> u8;
        fn CFStringCreateWithCString(
            alloc: CFAllocatorRef,
            c_str: *const i8,
            encoding: CFStringEncoding,
        ) -> CFStringRef;
    }

    #[link(name = "Carbon", kind = "framework")]
    extern "C" {
        fn IsSecureEventInputEnabled() -> i32;
        fn TISCopyCurrentKeyboardInputSource() -> TISInputSourceRef;
        fn TISCopyInputSourceForLanguage(lang: CFStringRef) -> TISInputSourceRef;
        fn TISSelectInputSource(source: TISInputSourceRef) -> i32;
        fn TISGetInputSourceProperty(source: TISInputSourceRef, key: CFStringRef) -> *const c_void;
        static kTISPropertyInputSourceIsASCIICapable: CFStringRef;
    }
}

// ═══════════════════════════════════════════════════════════════════════════
// Windows implementation
// ═══════════════════════════════════════════════════════════════════════════

#[allow(unused_imports)]
pub use macos_impl::{
    is_secure_input_enabled, restore_input_source, set_streaming_ascii_guard, switch_to_ascii,
    type_unicode_chunk, type_unicode_chunk_with_options, PreviousInputSource,
};
