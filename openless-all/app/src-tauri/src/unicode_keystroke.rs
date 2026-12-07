//! Platform-specific Unicode text injection and ASCII input-source management for streaming insertion.

#[allow(unused_imports)]
use tauri::{AppHandle, Runtime};

#[derive(Debug, thiserror::Error)]
pub enum TypeError {
    #[allow(dead_code)]
    #[error("{source} after {typed_chars} chars were sent")]
    Partial {
        typed_chars: usize,
        #[source]
        source: Box<TypeError>,
    },
    #[cfg(target_os = "macos")]
    #[error("CGEventSourceCreate returned null")]
    SourceAllocFailed,
    #[cfg(target_os = "macos")]
    #[error("CGEventCreateKeyboardEvent returned null")]
    EventAllocFailed,
    #[cfg(target_os = "macos")]
    #[error("Secure Event Input is enabled — synthetic keystrokes will be silently dropped")]
    SecureInputActive,
    #[cfg(target_os = "windows")]
    #[error("Windows SendInput failed: {0}")]
    SendInputFailed(String),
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

#[cfg(target_os = "macos")]
mod macos_impl {
    use super::{TisError, TypeError};
    use crate::types::MacosNewlineMode;
    use std::ffi::c_void;
    use std::time::Duration;
    use tauri::{AppHandle, Runtime};

    const INTER_KEYSTROKE_DELAY: Duration = Duration::from_millis(1);

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum MacKeystroke {
        ShiftReturn,
        LineFeed,
        Return,
        Swallow,
        Unicode,
    }

    /// Maps a character to its macOS keystroke representation according to `mode`.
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

    /// Token holding the previous macOS input source pointer for main-thread restoration.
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
                if &run[end..] == " " {
                    let last = run[..end].chars().next_back().expect("nonempty Unicode chunk");
                    end -= last.len_utf8();
                }
            }
            let chunk = &remaining[..end];
            if let Err(e) = send(chunk, kind) {
                return Err(partial_or_original(typed_chars, e));
            }
            typed_chars += chunk.chars().count();
            remaining = &remaining[end..];
            std::thread::sleep(if chunk == " " {
                Duration::from_millis(25)
            } else {
                INTER_KEYSTROKE_DELAY
            });
        }
        Ok(typed_chars)
    }

    const MAX_UNICODE_EVENT_UNITS: usize = 20;

    static ASCII_GUARD: parking_lot::Mutex<Option<std::sync::Arc<dyn Fn() + Send + Sync>>> =
        parking_lot::Mutex::new(None);

    pub(super) fn run_ascii_guard() {
        let guard = ASCII_GUARD.lock().clone();
        if let Some(guard) = guard {
            guard();
        }
    }

    pub fn set_streaming_ascii_guard<R: Runtime>(app: Option<AppHandle<R>>) {
        install_guard(app.map(|app| {
            std::sync::Arc::new(move || ensure_ascii_blocking(&app))
                as std::sync::Arc<dyn Fn() + Send + Sync>
        }));
    }

    pub(super) fn install_guard(guard: Option<std::sync::Arc<dyn Fn() + Send + Sync>>) {
        *ASCII_GUARD.lock() = guard;
    }

    fn ensure_ascii_blocking<R: Runtime>(app: &AppHandle<R>) {
        let (tx, rx) = std::sync::mpsc::channel();
        if app
            .run_on_main_thread(move || {
                let _ = tx.send(unsafe { ensure_ascii_on_main() });
            })
            .is_err()
        {
            return;
        }
        if let Ok(true) = rx.recv_timeout(Duration::from_millis(250)) {
            std::thread::sleep(Duration::from_millis(30));
        }
    }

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

    /// Constructs and posts a down/up `CGEvent` keyboard pair.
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

    pub fn is_secure_input_enabled() -> bool {
        unsafe { IsSecureEventInputEnabled() != 0 }
    }

    pub async fn switch_to_ascii<R: Runtime>(
        app: &AppHandle<R>,
    ) -> Result<Option<PreviousInputSource>, TisError> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || {
            let result = unsafe { switch_to_ascii_on_main() };
            let _ = tx.send(result);
        })
        .map_err(|e| TisError::MainThreadDispatch(e.to_string()))?;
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

    pub async fn restore_input_source<R: Runtime>(
        app: &AppHandle<R>,
        prev: Option<PreviousInputSource>,
    ) -> Result<(), TisError> {
        let Some(prev) = prev else {
            return Ok(());
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.run_on_main_thread(move || {
            let result = unsafe { restore_input_source_on_main(prev) };
            let _ = tx.send(result);
        })
        .map_err(|e| TisError::MainThreadDispatch(e.to_string()))?;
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

#[cfg(target_os = "windows")]
mod windows_impl {
    use super::{TisError, TypeError};
    use crate::types::WindowsSendInputNewlineMode;
    use std::time::Duration;
    use tauri::{AppHandle, Runtime};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
        KEYEVENTF_UNICODE, VIRTUAL_KEY, VK_RETURN, VK_SHIFT, VK_TAB,
    };

    const SENDINPUT_CHUNK_CHARS: usize = 16;
    const SENDINPUT_CHUNK_DELAY: Duration = Duration::from_millis(12);
    const INTER_KEYSTROKE_DELAY: Duration = Duration::from_millis(1);

    pub struct PreviousInputSource;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct WindowsSendInputOptions {
        pub newline_mode: WindowsSendInputNewlineMode,
    }

    impl Default for WindowsSendInputOptions {
        fn default() -> Self {
            Self {
                newline_mode: WindowsSendInputNewlineMode::Enter,
            }
        }
    }

    pub fn type_unicode_chunk(text: &str) -> Result<usize, TypeError> {
        type_unicode_chunk_with_options(text, WindowsSendInputOptions::default())
    }

    pub fn type_unicode_chunk_with_options(
        text: &str,
        options: WindowsSendInputOptions,
    ) -> Result<usize, TypeError> {
        type_unicode_chunk_with_sender(text, options, send_character)
    }

    fn type_unicode_chunk_with_sender(
        text: &str,
        options: WindowsSendInputOptions,
        send: impl FnMut(char, WindowsSendInputOptions) -> Result<(), TypeError>,
    ) -> Result<usize, TypeError> {
        type_unicode_chunk_with_sender_and_sleeper(text, options, send, std::thread::sleep)
    }

    fn type_unicode_chunk_with_sender_and_sleeper(
        text: &str,
        options: WindowsSendInputOptions,
        mut send: impl FnMut(char, WindowsSendInputOptions) -> Result<(), TypeError>,
        mut sleep: impl FnMut(Duration),
    ) -> Result<usize, TypeError> {
        if text.is_empty() {
            return Ok(0);
        }
        let mut typed_chars = 0;
        let mut sent_in_chunk = 0usize;
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            match super::classify_sendinput_char(ch) {
                super::SendInputCharKind::Skip => {
                    typed_chars += 1;
                    continue;
                }
                _ => {
                    if let Err(e) = send(ch, options) {
                        return Err(partial_or_original(typed_chars, e));
                    }
                }
            }
            typed_chars += 1;
            sent_in_chunk += 1;
            sleep(INTER_KEYSTROKE_DELAY);

            if sent_in_chunk >= SENDINPUT_CHUNK_CHARS && chars.peek().is_some() {
                sleep(SENDINPUT_CHUNK_DELAY);
                sent_in_chunk = 0;
            }
        }
        Ok(typed_chars)
    }

    fn send_character(ch: char, options: WindowsSendInputOptions) -> Result<(), TypeError> {
        match super::classify_sendinput_char(ch) {
            super::SendInputCharKind::Skip => Ok(()),
            super::SendInputCharKind::Newline => send_newline(options.newline_mode),
            super::SendInputCharKind::Tab => press_vk(VK_TAB),
            super::SendInputCharKind::Unicode => {
                let mut buf = [0u16; 2];
                for unit in ch.encode_utf16(&mut buf) {
                    send_utf16_unit(*unit, false)?;
                    send_utf16_unit(*unit, true)?;
                }
                Ok(())
            }
        }
    }

    #[cfg(test)]
    mod consumption_tests {
        use super::*;

        #[test]
        fn crlf_and_emoji_report_the_consumed_source_prefix() {
            let mut sent = String::new();
            let consumed = type_unicode_chunk_with_sender(
                "a\r\n🙂",
                WindowsSendInputOptions::default(),
                |ch, _| {
                    sent.push(ch);
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(sent, "a\n🙂");
            assert_eq!(consumed, 4);
        }

        #[test]
        fn pacing_crosses_write_boundaries_and_includes_final_event() {
            let mut sent = String::new();
            let mut sleeps = Vec::new();
            let mut send = |ch, _| {
                sent.push(ch);
                Ok(())
            };
            let mut sleep = |duration| sleeps.push(duration);

            type_unicode_chunk_with_sender_and_sleeper(
                "a",
                WindowsSendInputOptions::default(),
                &mut send,
                &mut sleep,
            )
            .unwrap();
            type_unicode_chunk_with_sender_and_sleeper(
                "b",
                WindowsSendInputOptions::default(),
                &mut send,
                &mut sleep,
            )
            .unwrap();

            assert_eq!(sent, "ab");
            assert_eq!(sleeps, vec![INTER_KEYSTROKE_DELAY, INTER_KEYSTROKE_DELAY]);
        }

        #[test]
        fn chunk_pause_follows_the_sixteenth_event() {
            let mut sleeps = Vec::new();
            let mut sleep = |duration| sleeps.push(duration);
            type_unicode_chunk_with_sender_and_sleeper(
                &"x".repeat(17),
                WindowsSendInputOptions::default(),
                |_, _| Ok(()),
                &mut sleep,
            )
            .unwrap();

            assert_eq!(sleeps.len(), 18);
            assert!(sleeps[..16].iter().all(|gap| *gap == INTER_KEYSTROKE_DELAY));
            assert_eq!(sleeps[16], SENDINPUT_CHUNK_DELAY);
            assert_eq!(sleeps[17], INTER_KEYSTROKE_DELAY);
        }

        #[test]
        fn partial_write_counts_swallowed_cr_but_not_the_failed_character() {
            let error = type_unicode_chunk_with_sender(
                "a\r\n🙂",
                WindowsSendInputOptions::default(),
                |ch, _| {
                    if ch == '\n' {
                        Err(TypeError::SendInputFailed("fixture".into()))
                    } else {
                        Ok(())
                    }
                },
            )
            .unwrap_err();
            assert_eq!(error.typed_chars(), 2);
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

    fn send_newline(mode: WindowsSendInputNewlineMode) -> Result<(), TypeError> {
        match mode {
            WindowsSendInputNewlineMode::Enter => press_vk(VK_RETURN),
            WindowsSendInputNewlineMode::ShiftEnter => press_shift_enter(),
            WindowsSendInputNewlineMode::CrLf => {
                send_utf16_unit(0x000D, false)?;
                send_utf16_unit(0x000D, true)?;
                send_utf16_unit(0x000A, false)?;
                send_utf16_unit(0x000A, true)
            }
        }
    }

    fn press_shift_enter() -> Result<(), TypeError> {
        send_vk(VK_SHIFT, false)?;
        press_vk(VK_RETURN)?;
        send_vk(VK_SHIFT, true)
    }

    fn press_vk(vk: VIRTUAL_KEY) -> Result<(), TypeError> {
        send_vk(vk, false)?;
        send_vk(vk, true)
    }

    fn send_vk(vk: VIRTUAL_KEY, key_up: bool) -> Result<(), TypeError> {
        let mut flags = KEYBD_EVENT_FLAGS(0);
        if key_up {
            flags |= KEYEVENTF_KEYUP;
        }
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let sent = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
        if sent == 1 {
            Ok(())
        } else {
            Err(TypeError::SendInputFailed(
                std::io::Error::last_os_error().to_string(),
            ))
        }
    }

    fn send_utf16_unit(unit: u16, key_up: bool) -> Result<(), TypeError> {
        let flags = if key_up {
            KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
        } else {
            KEYEVENTF_UNICODE
        };
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: unit,
                    dwFlags: KEYBD_EVENT_FLAGS(flags.0),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let sent = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
        if sent == 1 {
            Ok(())
        } else {
            Err(TypeError::SendInputFailed(
                std::io::Error::last_os_error().to_string(),
            ))
        }
    }

    pub async fn switch_to_ascii<R: Runtime>(
        _app: &AppHandle<R>,
    ) -> Result<Option<PreviousInputSource>, TisError> {
        Ok(None)
    }

    pub async fn restore_input_source<R: Runtime>(
        _app: &AppHandle<R>,
        _prev: Option<PreviousInputSource>,
    ) -> Result<(), TisError> {
        Ok(())
    }
}

#[cfg(target_os = "windows")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SendInputCharKind {
    Skip,
    Newline,
    Tab,
    Unicode,
}

#[cfg(target_os = "windows")]
pub(crate) fn classify_sendinput_char(ch: char) -> SendInputCharKind {
    match ch {
        '\r' => SendInputCharKind::Skip,
        '\n' => SendInputCharKind::Newline,
        '\t' => SendInputCharKind::Tab,
        _ => SendInputCharKind::Unicode,
    }
}

#[cfg(test)]
mod tests {
    use super::TypeError;

    #[cfg(target_os = "windows")]
    #[test]
    fn swallowed_carriage_returns_are_consumed_without_sending_input() {
        assert_eq!(super::type_unicode_chunk("\r\r").unwrap(), 2);
    }

    #[test]
    #[cfg(target_os = "macos")]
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
    #[cfg(target_os = "macos")]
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
    #[cfg(target_os = "macos")]
    fn line_feed_mode_sends_unicode_newline_for_terminal_tuis() {
        use super::macos_impl::{classify_mac_keystroke, MacKeystroke};
        use crate::types::MacosNewlineMode;

        assert_eq!(
            classify_mac_keystroke('\n', MacosNewlineMode::LineFeed),
            MacKeystroke::LineFeed
        );
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn every_char_counts_toward_typed_chars_including_swallowed_ones() {
        use super::macos_impl::classify_mac_keystroke;
        use crate::types::MacosNewlineMode;

        for mode in [
            MacosNewlineMode::Auto,
            MacosNewlineMode::ShiftReturn,
            MacosNewlineMode::LineFeed,
            MacosNewlineMode::Return,
        ] {
            let text = "上半句\r\n\r\n下半句";
            let counted = text
                .chars()
                .map(|ch| classify_mac_keystroke(ch, mode))
                .count();
            assert_eq!(counted, text.chars().count(), "{mode:?} 下计数必须守恒");
        }
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn mac_sender_seam_reports_consumed_prefix() {
        use super::macos_impl::{type_unicode_chunk_with_sender, MacKeystroke};
        use crate::types::MacosNewlineMode;

        let mut sent = Vec::new();
        let n = type_unicode_chunk_with_sender("胶囊\r样式", MacosNewlineMode::Auto, |ch, kind| {
            if kind != MacKeystroke::Swallow {
                sent.push(ch.to_string());
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(n, 5);
        assert_eq!(sent.concat(), "胶囊样式");

        let mut calls = 0;
        let err = type_unicode_chunk_with_sender("胶\r囊样式", MacosNewlineMode::Auto, |_, _| {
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
    #[cfg(target_os = "macos")]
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
            let count = type_unicode_chunk_with_sender(text, MacosNewlineMode::Auto, |chunk, kind| {
                assert!(chunk.encode_utf16().count() <= 20);
                assert_ne!(chunk, " ", "do not isolate spaces from their text run");
                if kind == MacKeystroke::Unicode { assert!(!chunk.contains('\n')); }
                received.push_str(chunk);
                Ok(())
            }).unwrap();
            assert_eq!(received, text);
            assert_eq!(count, text.chars().count());
        }
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn partial_unicode_run_counts_scalars_not_utf16_units() {
        use super::macos_impl::type_unicode_chunk_with_sender;
        use crate::types::MacosNewlineMode;
        let text = format!("{}tail", "😀".repeat(10));
        let mut calls = 0;
        let error = type_unicode_chunk_with_sender(&text, MacosNewlineMode::Auto, |_, _| {
            calls += 1;
            if calls == 2 { Err(TypeError::EventAllocFailed) } else { Ok(()) }
        }).unwrap_err();
        assert_eq!(error.typed_chars(), 10);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn streaming_ascii_guard_runs_only_while_installed() {
        use super::macos_impl::{install_guard, run_ascii_guard};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let hits = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&hits);
        install_guard(Some(Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        })));
        run_ascii_guard();
        run_ascii_guard();
        install_guard(None);
        run_ascii_guard();
        assert_eq!(hits.load(Ordering::SeqCst), 2);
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

    #[cfg(target_os = "macos")]
    fn platform_error() -> TypeError {
        TypeError::EventAllocFailed
    }

    #[cfg(target_os = "windows")]
    fn platform_error() -> TypeError {
        TypeError::SendInputFailed("fail".into())
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn expected_sendinput_typed_chars_includes_swallowed_carriage_return() {
        assert_eq!(super::expected_sendinput_typed_chars("a\r\nb"), 4);
        assert_eq!(super::expected_sendinput_typed_chars("hello"), 5);
        assert_eq!(super::expected_sendinput_typed_chars("\r\r\n"), 3);
    }

    #[cfg(target_os = "windows")]
    mod windows_sendinput_char_tests {
        use super::super::{classify_sendinput_char, SendInputCharKind};

        #[test]
        fn classify_skips_carriage_return() {
            assert!(matches!(
                classify_sendinput_char('\r'),
                SendInputCharKind::Skip
            ));
        }

        #[test]
        fn classify_newline_and_tab() {
            assert!(matches!(
                classify_sendinput_char('\n'),
                SendInputCharKind::Newline
            ));
            assert!(matches!(
                classify_sendinput_char('\t'),
                SendInputCharKind::Tab
            ));
        }

        #[test]
        fn classify_regular_text_as_unicode() {
            assert!(matches!(
                classify_sendinput_char('你'),
                SendInputCharKind::Unicode
            ));
        }
    }
}

/// Returns the consumed Unicode scalar count for `text` under Windows `SendInput`.
#[cfg(target_os = "windows")]
pub fn expected_sendinput_typed_chars(text: &str) -> usize {
    text.chars().count()
}

#[cfg(target_os = "macos")]
#[allow(unused_imports)]
pub use macos_impl::{
    is_secure_input_enabled, restore_input_source, set_streaming_ascii_guard, switch_to_ascii,
    type_unicode_chunk, type_unicode_chunk_with_options, PreviousInputSource,
};

#[cfg(target_os = "windows")]
#[allow(unused_imports)]
pub use windows_impl::{
    restore_input_source, switch_to_ascii, type_unicode_chunk, type_unicode_chunk_with_options,
    PreviousInputSource, WindowsSendInputOptions,
};
