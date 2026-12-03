//! 听写终态分类与胶囊自动收起时序的纯函数逻辑。

use std::time::Duration;

use openless_core::{BackendError, BackendErrorCode, DictationPhase};

pub const CAPSULE_AUTO_HIDE_DELAY_MS: u64 = 2000;

pub fn is_backend_error_code(message: &str) -> bool {
    matches!(
        message.trim(),
        "InvalidArgument"
            | "InvalidState"
            | "Busy"
            | "Cancelled"
            | "PermissionDenied"
            | "Unsupported"
            | "Provider"
            | "Persistence"
            | "Platform"
            | "OutcomeUnknown"
            | "Internal"
    )
}

/// 胶囊这一帧该显示什么；具体文案由宿主用本地化 key 渲染。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CapsuleOutcome {
    Inserted,
    Cancelled,
    Failed,
    Progress(String),
}

/// 相位 + message → 胶囊分类。绝不把内部错误码当文案。
pub fn capsule_outcome(phase: DictationPhase, message: Option<&str>) -> CapsuleOutcome {
    let message = message.unwrap_or("").trim();
    match phase {
        DictationPhase::Completed => CapsuleOutcome::Inserted,
        DictationPhase::Cancelled => CapsuleOutcome::Cancelled,
        DictationPhase::Failed => CapsuleOutcome::Failed,
        _ => {
            if message.is_empty() || message == "inserted" || is_backend_error_code(message) {
                CapsuleOutcome::Progress(String::new())
            } else {
                CapsuleOutcome::Progress(message.to_string())
            }
        }
    }
}

/// 终态收起延时：成功/失败 2 秒、取消立即；进行中（含 `Inserting`）不收起。
pub fn capsule_hide_delay(phase: DictationPhase) -> Option<Duration> {
    match phase {
        DictationPhase::Completed | DictationPhase::Failed => {
            Some(Duration::from_millis(CAPSULE_AUTO_HIDE_DELAY_MS))
        }
        DictationPhase::Cancelled => Some(Duration::ZERO),
        _ => None,
    }
}

/// 判断定时收起胶囊时该会话是否已结束且未被新会话替代。
pub fn capsule_hide_is_still_current(
    current_session: Option<&str>,
    scheduled_session: &str,
    phase: DictationPhase,
) -> bool {
    match current_session {
        None => true,
        Some(current) if current == scheduled_session => !phase_shows_capsule(phase),
        Some(_) => false,
    }
}

/// 返回快照中已消失且尚未安排收起的胶囊会话 id。
pub fn capsule_needs_fallback_dismissal(
    capsule_session: Option<&str>,
    live_session: Option<&str>,
    already_scheduled: Option<&str>,
) -> Option<String> {
    let capsule_session = capsule_session?;
    if live_session == Some(capsule_session) {
        return None;
    }
    if already_scheduled == Some(capsule_session) {
        return None;
    }
    Some(capsule_session.to_string())
}

pub fn vocab_card_allowed(phase: Option<DictationPhase>) -> bool {
    matches!(phase, None | Some(DictationPhase::Idle))
}

/// 仅进行中的听写相位需要按需拉起胶囊弹窗。
pub fn phase_shows_capsule(phase: DictationPhase) -> bool {
    matches!(
        phase,
        DictationPhase::Starting
            | DictationPhase::Recording
            | DictationPhase::Transcribing
            | DictationPhase::Polishing
            | DictationPhase::Inserting
    )
}

/// 停止/取消听写时忽略预期内错误（空音频/已结束/已取消）。
pub fn is_expected_stop_error(code: BackendErrorCode) -> bool {
    matches!(
        code,
        BackendErrorCode::InvalidArgument
            | BackendErrorCode::InvalidState
            | BackendErrorCode::Busy
            | BackendErrorCode::Cancelled
    )
}

pub fn normalize_stop_result<T>(
    result: Result<T, BackendError>,
) -> Result<Option<T>, BackendError> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if is_expected_stop_error(error.code) => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod vocab_card_tests {
    use super::vocab_card_allowed;
    use openless_core::DictationPhase;

    #[test]
    fn the_vocab_card_only_shows_without_a_dictation_session() {
        assert!(vocab_card_allowed(None));
        assert!(vocab_card_allowed(Some(DictationPhase::Idle)));
        for phase in [
            DictationPhase::Starting,
            DictationPhase::Recording,
            DictationPhase::Transcribing,
            DictationPhase::Polishing,
            DictationPhase::Inserting,
        ] {
            assert!(
                !vocab_card_allowed(Some(phase)),
                "{phase:?} is a live session and must keep the capsule"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_timing_matches_the_tauri_host_contract() {
        assert_eq!(
            capsule_hide_delay(DictationPhase::Completed),
            Some(Duration::from_millis(CAPSULE_AUTO_HIDE_DELAY_MS))
        );
        assert_eq!(
            capsule_hide_delay(DictationPhase::Failed),
            Some(Duration::from_millis(CAPSULE_AUTO_HIDE_DELAY_MS))
        );
        assert_eq!(
            capsule_hide_delay(DictationPhase::Cancelled),
            Some(Duration::ZERO)
        );
        for phase in [
            DictationPhase::Idle,
            DictationPhase::Starting,
            DictationPhase::Recording,
            DictationPhase::Transcribing,
            DictationPhase::Polishing,
            DictationPhase::Inserting,
        ] {
            assert_eq!(capsule_hide_delay(phase), None, "{phase:?} must stay up");
        }
    }

    #[test]
    fn silence_failure_is_a_normal_terminal_state() {
        let phase = DictationPhase::Failed;
        assert_eq!(
            capsule_outcome(phase, Some("InvalidArgument")),
            CapsuleOutcome::Failed
        );
        assert_eq!(
            capsule_hide_delay(phase),
            Some(Duration::from_millis(CAPSULE_AUTO_HIDE_DELAY_MS))
        );
        assert!(is_expected_stop_error(BackendErrorCode::InvalidArgument));
    }

    #[test]
    fn backend_error_codes_never_become_capsule_copy() {
        for code in [
            "InvalidArgument",
            "InvalidState",
            "Busy",
            "Cancelled",
            "PermissionDenied",
            "Unsupported",
            "Provider",
            "Persistence",
            "Platform",
            "OutcomeUnknown",
            "Internal",
        ] {
            assert!(is_backend_error_code(code), "{code} is an internal code");
            assert_eq!(
                capsule_outcome(DictationPhase::Transcribing, Some(code)),
                CapsuleOutcome::Progress(String::new()),
                "{code} must not reach the capsule"
            );
        }
        assert!(!is_backend_error_code("12 characters"));
        assert!(!is_backend_error_code(""));
    }

    #[test]
    fn progress_messages_still_pass_through() {
        assert_eq!(
            capsule_outcome(DictationPhase::Transcribing, Some("12 characters")),
            CapsuleOutcome::Progress("12 characters".to_string())
        );
        assert_eq!(
            capsule_outcome(DictationPhase::Polishing, Some("inserted")),
            CapsuleOutcome::Progress(String::new())
        );
        assert_eq!(
            capsule_outcome(DictationPhase::Recording, None),
            CapsuleOutcome::Progress(String::new())
        );
    }

    #[test]
    fn a_new_session_cancels_the_pending_dismissal() {
        assert!(capsule_hide_is_still_current(
            Some("s1"),
            "s1",
            DictationPhase::Completed
        ));
        assert!(!capsule_hide_is_still_current(
            Some("s2"),
            "s1",
            DictationPhase::Completed
        ));
        assert!(!capsule_hide_is_still_current(
            Some("s1"),
            "s1",
            DictationPhase::Recording
        ));
    }

    #[test]
    fn a_session_that_vanishes_without_a_terminal_event_still_hides_the_capsule() {
        assert_eq!(
            capsule_needs_fallback_dismissal(Some("s1"), None, None),
            Some("s1".to_string())
        );
        assert_eq!(
            capsule_needs_fallback_dismissal(Some("s1"), Some("s1"), None),
            None
        );
        assert_eq!(
            capsule_needs_fallback_dismissal(Some("s1"), None, Some("s1")),
            None
        );
        assert_eq!(
            capsule_needs_fallback_dismissal(Some("s1"), Some("s2"), None),
            Some("s1".to_string())
        );
        assert_eq!(capsule_needs_fallback_dismissal(None, None, None), None);
    }

    #[test]
    fn a_vanished_session_hides_the_capsule_through_the_fallback_path() {
        let session = capsule_needs_fallback_dismissal(Some("s1"), None, None)
            .expect("a vanished session must be picked up");
        assert_eq!(
            capsule_hide_delay(DictationPhase::Failed),
            Some(Duration::from_millis(CAPSULE_AUTO_HIDE_DELAY_MS))
        );
        assert!(capsule_hide_is_still_current(
            None,
            &session,
            DictationPhase::Idle
        ));
    }

    #[test]
    fn the_failure_path_ends_with_a_dismissal() {
        assert_eq!(
            capsule_hide_delay(DictationPhase::Failed),
            Some(Duration::from_millis(CAPSULE_AUTO_HIDE_DELAY_MS))
        );
        assert!(capsule_hide_is_still_current(
            None,
            "session",
            DictationPhase::Idle
        ));
        assert!(!capsule_hide_is_still_current(
            Some("next"),
            "session",
            DictationPhase::Starting
        ));
    }

    #[test]
    fn the_core_reset_after_a_terminal_phase_still_dismisses_the_capsule() {
        for phase in [
            DictationPhase::Idle,
            DictationPhase::Completed,
            DictationPhase::Failed,
            DictationPhase::Cancelled,
        ] {
            assert!(
                capsule_hide_is_still_current(None, "s1", phase),
                "a finished session ({phase:?}) must still hide the capsule"
            );
            assert!(capsule_hide_is_still_current(Some("s1"), "s1", phase));
        }
    }

    #[test]
    fn only_in_flight_phases_spawn_a_capsule() {
        for phase in [
            DictationPhase::Starting,
            DictationPhase::Recording,
            DictationPhase::Transcribing,
            DictationPhase::Polishing,
            DictationPhase::Inserting,
        ] {
            assert!(
                phase_shows_capsule(phase),
                "{phase:?} must be able to spawn"
            );
        }
        for phase in [
            DictationPhase::Idle,
            DictationPhase::Completed,
            DictationPhase::Cancelled,
            DictationPhase::Failed,
        ] {
            assert!(!phase_shows_capsule(phase), "{phase:?} must not re-spawn");
        }
    }

    #[test]
    fn expected_stop_errors_do_not_become_failures() {
        for code in [
            BackendErrorCode::InvalidArgument,
            BackendErrorCode::InvalidState,
            BackendErrorCode::Busy,
            BackendErrorCode::Cancelled,
        ] {
            assert!(
                normalize_stop_result::<()>(Err(BackendError::new(code, "boom")))
                    .unwrap()
                    .is_none(),
                "{code:?} is an expected stop outcome"
            );
        }
        let real = normalize_stop_result::<()>(Err(BackendError::new(
            BackendErrorCode::Provider,
            "upstream 500",
        )));
        assert_eq!(real.unwrap_err().code, BackendErrorCode::Provider);
        assert_eq!(
            normalize_stop_result(Ok(7)).unwrap(),
            Some(7),
            "successful stops keep their value"
        );
    }
}
