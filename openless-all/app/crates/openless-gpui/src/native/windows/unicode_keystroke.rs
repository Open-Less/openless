#[derive(Debug, thiserror::Error)]
pub enum TypeError {
    #[allow(dead_code)]
    #[error("{source} after {typed_chars} chars were sent")]
    Partial {
        typed_chars: usize,
        #[source]
        source: Box<TypeError>,
    },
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

mod windows_impl {
    use super::TypeError;
    use crate::types::WindowsSendInputNewlineMode;
    use std::time::Duration;

    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
        KEYEVENTF_UNICODE, VIRTUAL_KEY, VK_RETURN, VK_SHIFT, VK_TAB,
    };

    const SENDINPUT_CHUNK_CHARS: usize = 16;
    const SENDINPUT_CHUNK_DELAY: Duration = Duration::from_millis(12);
    // Rapid mixed-script SendInput bursts can drop characters in the target.
    const INTER_KEYSTROKE_DELAY: Duration = Duration::from_millis(1);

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
            // typed_chars is the consumed prefix of source Unicode scalars, not
            // a system keystroke count. A safely swallowed CR is also consumed,
            // otherwise Core would misjudge complete CRLF input as a partial
            // failure; on a send failure the current char is not consumed,
            // preserving the exact completed prefix for final reconciliation.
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
            // Sleep after every event, including the final event in this write. The latter is
            // what preserves a gap when streaming reconciliation starts the next write later.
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
}

/// Per-character send classification for SendInput. Consumption counting and
/// send method are separate: even a Skip sends no system event, the Unicode
/// scalar passed in by the caller has been processed and must count toward the
/// consumed prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SendInputCharKind {
    /// `\r`: no system event (CRLF produces one newline), but counts toward the
    /// consumed source prefix.
    Skip,
    /// `\n`: sent as a newline (mode chosen by
    /// `WindowsSendInputOptions::newline_mode`).
    Newline,
    /// `\t`: sent as a Tab keystroke.
    Tab,
    /// All other characters: sent as UTF-16 Unicode events, code unit by code
    /// unit.
    Unicode,
}

pub(crate) fn classify_sendinput_char(ch: char) -> SendInputCharKind {
    match ch {
        '\r' => SendInputCharKind::Skip,
        '\n' => SendInputCharKind::Newline,
        '\t' => SendInputCharKind::Tab,
        _ => SendInputCharKind::Unicode,
    }
}

/// Number of Unicode scalars consumed when Windows SendInput successfully
/// consumes the whole input, including CRs that send no keystroke. Matches the
/// Core streaming-insertion written_chars contract; must not become a UTF-16
/// unit count or a keystroke event count.
pub fn expected_sendinput_typed_chars(text: &str) -> usize {
    text.chars().count()
}

// ═══════════════════════════════════════════════════════════════════════════
// Public re-exports (cfg-dispatched to the matching implementation)
// ═══════════════════════════════════════════════════════════════════════════

#[allow(unused_imports)]
pub use windows_impl::{
    type_unicode_chunk, type_unicode_chunk_with_options, WindowsSendInputOptions,
};
