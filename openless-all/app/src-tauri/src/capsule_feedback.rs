//! Noninteractive feedback on the existing shared capsule surface.
use openless_core::{
    shared_types::{default_capsule_sensitivity, UserPreferences},
    CapsulePayload, CapsuleState, CapsuleStyle, DictationInsertStatus, DictationPhase,
    DictationResult, DictationStateSnapshot, VoiceActivationPhase, VoiceActivationStateSnapshot,
};

pub(crate) const CAPSULE_AUTO_HIDE_DELAY_MS: u64 = 2000;

/// Sync entering WebView capsule frames with latest style and sensitivity preferences.
pub(crate) fn apply_entering_capsule_preferences(
    payload: &mut CapsulePayload,
    preferences: &UserPreferences,
) {
    payload.capsule_style = preferences.capsule_style;
    payload.capsule_sensitivity = if preferences.capsule_sensitivity.is_finite() {
        preferences.capsule_sensitivity.clamp(0.5, 2.5)
    } else {
        default_capsule_sensitivity()
    };
}

pub(crate) fn core_capsule_hide_delay(state: CapsuleState) -> Option<u64> {
    match state {
        CapsuleState::Done | CapsuleState::Error => Some(CAPSULE_AUTO_HIDE_DELAY_MS),
        CapsuleState::Cancelled => Some(0),
        _ => None,
    }
}

pub(crate) fn dictation_completion_payload(
    result: &DictationResult,
    current: &DictationStateSnapshot,
    style: CapsuleStyle,
) -> Option<CapsulePayload> {
    if current
        .session_id
        .is_some_and(|session| session != result.session_id)
    {
        return None;
    }
    let message = match &result.inserted {
        DictationInsertStatus::Inserted => "已输入",
        DictationInsertStatus::PasteSent => "已发送粘贴，请确认",
        DictationInsertStatus::CopiedFallback => "已复制，请手动粘贴",
        DictationInsertStatus::NotRequested => "处理完成",
    };
    Some(CapsulePayload {
        reference_count: 0,
        reference_notice: None,
        session_id: Some(result.session_id.to_string()),
        state: CapsuleState::Done,
        level: 0.0,
        elapsed_ms: result.duration_ms,
        message: Some(message.into()),
        inserted_chars: Some(
            u32::try_from(result.polished_text.chars().count()).unwrap_or(u32::MAX),
        ),
        translation: false,
        skip_auto_style: false,
        style_pack_id: None,
        style_pack_name: None,
        operating: false,
        warming: false,
        capsule_style: style,
        capsule_sensitivity: 1.0,
        selection_polish: false,
        qa: false,
    })
}

#[derive(Default)]
pub(crate) struct VoiceActivationFeedback {
    pending: Option<(bool, u64)>,
}

impl VoiceActivationFeedback {
    pub(crate) fn request(&mut self, intent: Option<(bool, u64)>) {
        self.pending = intent;
    }

    pub(crate) fn complete(
        &mut self,
        state: &VoiceActivationStateSnapshot,
        latest: Option<&VoiceActivationStateSnapshot>,
        intent: Option<(bool, u64)>,
    ) -> Option<bool> {
        let (enabled, _) = self.pending?;
        if self.pending != intent {
            self.pending = None;
            return None;
        }
        let latest = latest?;
        use VoiceActivationPhase::*;
        if matches!(
            latest.phase,
            Unavailable | PermissionDenied | MicBusy | Failed
        ) || (enabled
            && matches!(
                latest.phase,
                WakeDetected | HandingOff | ListeningForFinish | Finishing
            ))
        {
            self.pending = None;
            return None;
        }
        if state != latest {
            return None;
        }
        if state.phase == if enabled { ListeningForWake } else { Paused } {
            self.pending = None;
            return Some(enabled);
        }
        None
    }
}

pub(crate) fn can_present_feedback(
    capsule: Option<CapsuleState>,
    dictation: DictationPhase,
    other_owner: bool,
) -> bool {
    !other_owner
        && matches!(
            dictation,
            DictationPhase::Idle
                | DictationPhase::Completed
                | DictationPhase::Cancelled
                | DictationPhase::Failed
        )
        && !matches!(
            capsule,
            Some(CapsuleState::Recording | CapsuleState::Transcribing | CapsuleState::Polishing)
        )
}

pub(crate) fn voice_activation_payload(enabled: bool, style: CapsuleStyle) -> CapsulePayload {
    CapsulePayload {
        reference_count: 0,
        reference_notice: None,
        session_id: None,
        state: CapsuleState::Done,
        level: 0.0,
        elapsed_ms: 0,
        message: Some(
            if enabled {
                "唤醒监听已开启"
            } else {
                "唤醒监听已暂停"
            }
            .into(),
        ),
        inserted_chars: None,
        translation: false,
        skip_auto_style: false,
        style_pack_id: None,
        style_pack_name: None,
        operating: false,
        warming: false,
        capsule_style: style,
        capsule_sensitivity: 1.0,
        selection_polish: false,
        qa: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(phase: VoiceActivationPhase, generation: u64) -> VoiceActivationStateSnapshot {
        VoiceActivationStateSnapshot {
            phase,
            activation_generation: generation,
            session_id: None,
            message: None,
        }
    }

    #[test]
    fn only_a_successful_explicit_click_confirms_once() {
        let mut feedback = VoiceActivationFeedback::default();
        let paused = state(VoiceActivationPhase::Paused, 1);
        assert_eq!(
            feedback.complete(&paused, Some(&paused), Some((false, 1))),
            None
        );
        for enabled in [true, false] {
            let intent = Some((enabled, 2));
            feedback.request(intent);
            let pending = state(
                if enabled {
                    VoiceActivationPhase::Starting
                } else {
                    VoiceActivationPhase::Pausing
                },
                2,
            );
            assert_eq!(feedback.complete(&pending, Some(&pending), intent), None);
            let done = state(
                if enabled {
                    VoiceActivationPhase::ListeningForWake
                } else {
                    VoiceActivationPhase::Paused
                },
                3,
            );
            assert_eq!(feedback.complete(&done, Some(&done), intent), Some(enabled));
            assert_eq!(feedback.complete(&done, Some(&done), intent), None);
            assert_eq!(feedback.complete(&pending, Some(&pending), intent), None);
            assert_eq!(feedback.complete(&done, Some(&done), intent), None);
        }
    }

    #[test]
    fn stale_states_and_rapid_intent_changes_do_not_confirm_old_requests() {
        let mut feedback = VoiceActivationFeedback::default();
        feedback.request(Some((true, 2)));
        let listening = state(VoiceActivationPhase::ListeningForWake, 2);
        let pausing = state(VoiceActivationPhase::Pausing, 3);
        assert_eq!(
            feedback.complete(&listening, Some(&pausing), Some((false, 3))),
            None
        );
        feedback.request(Some((false, 3)));
        assert_eq!(
            feedback.complete(&listening, Some(&pausing), Some((false, 3))),
            None
        );
        let paused = state(VoiceActivationPhase::Paused, 4);
        assert_eq!(
            feedback.complete(&paused, Some(&paused), Some((false, 3))),
            Some(false)
        );
        feedback.request(Some((true, 5)));
        assert_eq!(
            feedback.complete(&listening, Some(&paused), Some((true, 5))),
            None
        );
        feedback.request(None);
        assert_eq!(
            feedback.complete(&listening, Some(&listening), Some((true, 5))),
            None
        );
    }

    #[test]
    fn failure_or_wake_handoff_discards_a_delayed_enable_hint() {
        for phase in [
            VoiceActivationPhase::Unavailable,
            VoiceActivationPhase::PermissionDenied,
            VoiceActivationPhase::MicBusy,
            VoiceActivationPhase::Failed,
            VoiceActivationPhase::WakeDetected,
            VoiceActivationPhase::HandingOff,
            VoiceActivationPhase::ListeningForFinish,
            VoiceActivationPhase::Finishing,
        ] {
            let mut feedback = VoiceActivationFeedback::default();
            let intent = Some((true, 1));
            feedback.request(intent);
            let next = state(phase, 2);
            assert_eq!(feedback.complete(&next, Some(&next), intent), None);
            let rearmed = state(VoiceActivationPhase::ListeningForWake, 3);
            assert_eq!(feedback.complete(&rearmed, Some(&rearmed), intent), None);
        }
    }

    #[test]
    fn pause_waits_for_body_finalization_before_confirming() {
        let mut feedback = VoiceActivationFeedback::default();
        let intent = Some((false, 7));
        feedback.request(intent);
        for phase in [
            VoiceActivationPhase::Finishing,
            VoiceActivationPhase::Disabled,
        ] {
            let pending = state(phase, 8);
            assert_eq!(feedback.complete(&pending, Some(&pending), intent), None);
        }
        let paused = state(VoiceActivationPhase::Paused, 9);
        assert_eq!(
            feedback.complete(&paused, Some(&paused), intent),
            Some(false)
        );
    }

    #[test]
    fn active_capsule_owners_always_take_priority() {
        assert!(can_present_feedback(None, DictationPhase::Idle, false));
        for phase in [
            DictationPhase::Starting,
            DictationPhase::Recording,
            DictationPhase::Transcribing,
            DictationPhase::Polishing,
            DictationPhase::Inserting,
        ] {
            assert!(!can_present_feedback(
                Some(CapsuleState::Done),
                phase,
                false
            ));
        }
        for capsule in [
            CapsuleState::Recording,
            CapsuleState::Transcribing,
            CapsuleState::Polishing,
        ] {
            assert!(!can_present_feedback(
                Some(capsule),
                DictationPhase::Idle,
                false
            ));
        }
        assert!(!can_present_feedback(
            Some(CapsuleState::Done),
            DictationPhase::Idle,
            true
        ));
    }

    #[test]
    fn both_capsule_styles_use_done_message_and_the_existing_two_second_hide() {
        for style in [CapsuleStyle::Classic, CapsuleStyle::Siri] {
            for enabled in [true, false] {
                let payload = voice_activation_payload(enabled, style);
                assert_eq!(payload.state, CapsuleState::Done);
                assert_eq!(core_capsule_hide_delay(payload.state), Some(2000));
                assert_eq!(
                    payload.message.as_deref(),
                    Some(if enabled {
                        "唤醒监听已开启"
                    } else {
                        "唤醒监听已暂停"
                    })
                );
                assert_eq!(payload.capsule_style, style);
                assert!(!payload.selection_polish && !payload.warming && !payload.operating);
                assert!(!payload.qa);
                assert!(payload.session_id.is_none());
            }
        }
        assert_eq!(core_capsule_hide_delay(CapsuleState::Recording), None);
        assert_eq!(core_capsule_hide_delay(CapsuleState::Error), Some(2000));
        assert_eq!(core_capsule_hide_delay(CapsuleState::Cancelled), Some(0));
    }

    #[test]
    fn entering_capsule_preferences_sync_both_style_and_clamped_sensitivity() {
        let mut payload = voice_activation_payload(true, CapsuleStyle::Classic);
        let mut preferences = UserPreferences {
            capsule_style: CapsuleStyle::Typeless,
            capsule_sensitivity: 1.85,
            ..UserPreferences::default()
        };

        apply_entering_capsule_preferences(&mut payload, &preferences);
        assert_eq!(payload.capsule_style, CapsuleStyle::Typeless);
        assert_eq!(payload.capsule_sensitivity, 1.85);

        preferences.capsule_style = CapsuleStyle::Siri;
        preferences.capsule_sensitivity = f32::NAN;
        apply_entering_capsule_preferences(&mut payload, &preferences);
        assert_eq!(payload.capsule_style, CapsuleStyle::Siri);
        assert_eq!(payload.capsule_sensitivity, 1.0);

        preferences.capsule_sensitivity = 9.0;
        apply_entering_capsule_preferences(&mut payload, &preferences);
        assert_eq!(payload.capsule_sensitivity, 2.5);
    }
}
