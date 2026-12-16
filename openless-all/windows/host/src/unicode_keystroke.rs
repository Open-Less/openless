#[allow(unused_imports)]
use crate::desktop_host::AppHandle;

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

#[derive(Debug, thiserror::Error)]
pub enum TisError {
    #[error("dispatch to main thread failed: {0}")]
    MainThreadDispatch(String),
    #[error("TISCopyInputSourceForLanguage(\"en\") returned null — ABC source not installed?")]
    AbcSourceNotFound,
    #[error("TISSelectInputSource failed: OSStatus={0}")]
    SelectFailed(i32),
}

mod windows_impl {
    use super::{TisError, TypeError};
    use crate::types::WindowsSendInputNewlineMode;
    use std::time::Duration;
    use crate::desktop_host::AppHandle;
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

    pub async fn switch_to_ascii(
        _app: &AppHandle,
    ) -> Result<Option<PreviousInputSource>, TisError> {
        Ok(None)
    }

    pub async fn restore_input_source(
        _app: &AppHandle,
        _prev: Option<PreviousInputSource>,
    ) -> Result<(), TisError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SendInputCharKind {
    Skip,
    Newline,
    Tab,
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

#[cfg(test)]
mod tests {
    use super::TypeError;

    #[test]
    fn swallowed_carriage_returns_are_consumed_without_sending_input() {
        assert_eq!(super::type_unicode_chunk("\r\r").unwrap(), 2);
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
        TypeError::SendInputFailed("fail".into())
    }

    #[test]
    fn expected_sendinput_typed_chars_includes_swallowed_carriage_return() {
        assert_eq!(super::expected_sendinput_typed_chars("a\r\nb"), 4);
        assert_eq!(super::expected_sendinput_typed_chars("hello"), 5);
        assert_eq!(super::expected_sendinput_typed_chars("\r\r\n"), 3);
    }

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

pub fn expected_sendinput_typed_chars(text: &str) -> usize {
    text.chars().count()
}

#[allow(unused_imports)]
pub use windows_impl::{
    restore_input_source, switch_to_ascii, type_unicode_chunk, type_unicode_chunk_with_options,
    PreviousInputSource, WindowsSendInputOptions,
};
