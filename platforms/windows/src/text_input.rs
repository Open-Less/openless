//! Pure per-character and chunk-boundary guard driver for Windows `SendInput`
//! text delivery so focus switches, user input preemption, cancellation, and
//! partial dispatch failures halt immediately without duplicate fallback.

use std::time::Duration;

#[derive(Clone, Copy, Eq, PartialEq)]
enum Dispatch {
    Sent,
    NotSent,
    Uncertain,
}

const INTER_KEYSTROKE_DELAY: Duration = Duration::from_millis(1);
const SENDINPUT_CHUNK_CHARS: usize = 16;
const SENDINPUT_CHUNK_DELAY: Duration = Duration::from_millis(12);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardedSendInputStopReason {
    Cancelled,
    TargetChanged,
    InputPreempted,
    SendFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardedSendInputResult {
    Completed {
        typed_chars: usize,
    },
    StoppedBeforeAnyInput(GuardedSendInputStopReason),
    InterruptedAfterPartial {
        typed_chars: usize,
        reason: GuardedSendInputStopReason,
    },
}

fn drive_guarded_sendinput(
    text: &str,
    mut check_fast: impl FnMut() -> Result<(), GuardedSendInputStopReason>,
    mut check_boundary: impl FnMut() -> Result<(), GuardedSendInputStopReason>,
    mut send_char: impl FnMut(char) -> Dispatch,
    mut sleep: impl FnMut(Duration),
) -> GuardedSendInputResult {
    if text.is_empty() {
        return GuardedSendInputResult::Completed { typed_chars: 0 };
    }
    let mut typed_chars = 0usize;
    let mut dispatched_any = false;
    let mut sent_in_chunk = 0usize;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if let Err(reason) = check_fast() {
            return if dispatched_any {
                GuardedSendInputResult::InterruptedAfterPartial {
                    typed_chars,
                    reason,
                }
            } else {
                GuardedSendInputResult::StoppedBeforeAnyInput(reason)
            };
        }
        if ch == '\r' {
            typed_chars += 1;
            continue;
        }
        let dispatch = send_char(ch);
        if dispatch != Dispatch::Sent {
            return if dispatched_any || dispatch == Dispatch::Uncertain {
                GuardedSendInputResult::InterruptedAfterPartial {
                    typed_chars,
                    reason: GuardedSendInputStopReason::SendFailed,
                }
            } else {
                GuardedSendInputResult::StoppedBeforeAnyInput(
                    GuardedSendInputStopReason::SendFailed,
                )
            };
        }
        dispatched_any = true;
        sleep(INTER_KEYSTROKE_DELAY);
        typed_chars += 1;
        sent_in_chunk += 1;

        if sent_in_chunk >= SENDINPUT_CHUNK_CHARS && chars.peek().is_some() {
            sleep(SENDINPUT_CHUNK_DELAY);
            sent_in_chunk = 0;
            if let Err(reason) = check_boundary() {
                return GuardedSendInputResult::InterruptedAfterPartial {
                    typed_chars,
                    reason,
                };
            }
        }
    }
    GuardedSendInputResult::Completed { typed_chars }
}

#[cfg(windows)]
pub fn type_unicode_chunk_guarded(
    text: &str,
    newline: openless_core::shared_types::WindowsSendInputNewlineMode,
    check_fast: impl FnMut() -> Result<(), GuardedSendInputStopReason>,
    check_boundary: impl FnMut() -> Result<(), GuardedSendInputStopReason>,
) -> GuardedSendInputResult {
    drive_guarded_sendinput(
        text,
        check_fast,
        check_boundary,
        |ch| native::send_character(ch, newline),
        std::thread::sleep,
    )
}

#[cfg(windows)]
mod native {
    use super::Dispatch;
    use openless_core::shared_types::WindowsSendInputNewlineMode;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
        KEYEVENTF_UNICODE, VIRTUAL_KEY, VK_RETURN, VK_SHIFT, VK_TAB,
    };

    fn key(vk: VIRTUAL_KEY, scan: u16, up: bool) -> INPUT {
        let mut flags = if vk.0 == 0 {
            KEYEVENTF_UNICODE
        } else {
            KEYBD_EVENT_FLAGS(0)
        };
        if up {
            flags |= KEYEVENTF_KEYUP;
        }
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn submit(events: &[INPUT], releases: &[&[usize]]) -> Dispatch {
        // A single SendInput keeps modifiers and surrogate pairs from being
        // interleaved with unrelated physical key events.
        let size = std::mem::size_of::<INPUT>() as i32;
        let count = unsafe { SendInput(events, size) } as usize;
        if count == events.len() {
            return Dispatch::Sent;
        }
        if count == 0 {
            return Dispatch::NotSent;
        }
        // Release only keys whose down event was accepted and whose up event
        // is missing. A partial first character also forbids a full-text retry.
        if let Some(pending) = releases.get(count - 1) {
            for &index in *pending {
                let _ = unsafe { SendInput(&events[index..=index], size) };
            }
        }
        Dispatch::Uncertain
    }

    fn press(vk: VIRTUAL_KEY, scan: u16) -> Dispatch {
        submit(&[key(vk, scan, false), key(vk, scan, true)], &[&[1]])
    }

    pub(super) fn send_character(ch: char, newline: WindowsSendInputNewlineMode) -> Dispatch {
        let unicode = VIRTUAL_KEY(0);
        let mut units = [0_u16; 2];
        let pair = match ch {
            '\t' => return press(VK_TAB, 0),
            '\n' => match newline {
                WindowsSendInputNewlineMode::Enter => return press(VK_RETURN, 0),
                WindowsSendInputNewlineMode::ShiftEnter => {
                    return submit(
                        &[
                            key(VK_SHIFT, 0, false),
                            key(VK_RETURN, 0, false),
                            key(VK_RETURN, 0, true),
                            key(VK_SHIFT, 0, true),
                        ],
                        &[&[3], &[2, 3], &[3]],
                    )
                }
                WindowsSendInputNewlineMode::CrLf => [13, 10],
            },
            _ => {
                if ch.encode_utf16(&mut units).len() == 1 {
                    return press(unicode, units[0]);
                }
                units
            }
        };
        submit(
            &[
                key(unicode, pair[0], false),
                key(unicode, pair[0], true),
                key(unicode, pair[1], false),
                key(unicode, pair[1], true),
            ],
            &[&[1], &[], &[3]],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_before_first_dispatched_event_reports_zero_input_even_after_swallowed_cr() {
        let mut calls = 0usize;
        let mut sent = String::new();
        let result = drive_guarded_sendinput(
            "\r\nabc",
            || {
                calls += 1;
                if calls == 2 {
                    Err(GuardedSendInputStopReason::TargetChanged)
                } else {
                    Ok(())
                }
            },
            || Ok(()),
            |ch| {
                sent.push(ch);
                Dispatch::Sent
            },
            |_| panic!("must not sleep before sending"),
        );
        assert_eq!(
            result,
            GuardedSendInputResult::StoppedBeforeAnyInput(
                GuardedSendInputStopReason::TargetChanged
            )
        );
        assert!(sent.is_empty());
    }

    #[test]
    fn mid_chunk_focus_or_preemption_stops_immediately_as_partial() {
        let mut sent = String::new();
        let mut checks = 0;
        let result = drive_guarded_sendinput(
            "hello",
            || {
                checks += 1;
                if checks == 3 {
                    Err(GuardedSendInputStopReason::InputPreempted)
                } else {
                    Ok(())
                }
            },
            || Ok(()),
            |ch| {
                sent.push(ch);
                Dispatch::Sent
            },
            |_| {},
        );
        assert_eq!(
            result,
            GuardedSendInputResult::InterruptedAfterPartial {
                typed_chars: 2,
                reason: GuardedSendInputStopReason::InputPreempted,
            }
        );
        assert_eq!(sent, "he");
    }

    #[test]
    fn chunk_boundary_rechecks_after_sixteenth_character_and_stops_on_control_change() {
        let text = "x".repeat(20);
        let mut sent = 0usize;
        let mut sleeps = Vec::new();
        let mut boundary_checks = 0usize;
        let result = drive_guarded_sendinput(
            &text,
            || Ok(()),
            || {
                boundary_checks += 1;
                Err(GuardedSendInputStopReason::TargetChanged)
            },
            |_| {
                sent += 1;
                Dispatch::Sent
            },
            |duration| sleeps.push(duration),
        );
        assert_eq!(
            result,
            GuardedSendInputResult::InterruptedAfterPartial {
                typed_chars: 16,
                reason: GuardedSendInputStopReason::TargetChanged,
            }
        );
        assert_eq!(sent, 16);
        assert_eq!(boundary_checks, 1);
        assert_eq!(sleeps[..16], [INTER_KEYSTROKE_DELAY; 16]);
        assert_eq!(sleeps[16..], [SENDINPUT_CHUNK_DELAY]);
    }

    #[test]
    fn send_failure_on_first_char_vs_later_char_stays_distinct() {
        assert_eq!(
            drive_guarded_sendinput("🙂", || Ok(()), || Ok(()), |_| Dispatch::Uncertain, |_| {}),
            GuardedSendInputResult::InterruptedAfterPartial {
                typed_chars: 0,
                reason: GuardedSendInputStopReason::SendFailed
            }
        );
        let mut attempts = 0;
        assert_eq!(
            drive_guarded_sendinput(
                "abc",
                || Ok(()),
                || Ok(()),
                |_| {
                    attempts += 1;
                    Dispatch::NotSent
                },
                |_| panic!("a rejected event cannot require a wait"),
            ),
            GuardedSendInputResult::StoppedBeforeAnyInput(GuardedSendInputStopReason::SendFailed)
        );
        assert_eq!(attempts, 1);

        let mut sent = 0usize;
        attempts = 0;
        assert_eq!(
            drive_guarded_sendinput(
                "abc",
                || Ok(()),
                || Ok(()),
                |_| {
                    attempts += 1;
                    if sent == 1 {
                        Dispatch::NotSent
                    } else {
                        sent += 1;
                        Dispatch::Sent
                    }
                },
                |_| {},
            ),
            GuardedSendInputResult::InterruptedAfterPartial {
                typed_chars: 1,
                reason: GuardedSendInputStopReason::SendFailed,
            }
        );
        assert_eq!((attempts, sent), (2, 1));
    }

    #[test]
    fn complete_crlf_and_emoji_stream_counts_all_source_chars() {
        let mut sent = String::new();
        let result = drive_guarded_sendinput(
            "a\r\n🙂",
            || Ok(()),
            || Ok(()),
            |ch| {
                sent.push(ch);
                Dispatch::Sent
            },
            |_| {},
        );
        assert_eq!(result, GuardedSendInputResult::Completed { typed_chars: 4 });
        assert_eq!(sent, "a\n🙂");
    }
}
