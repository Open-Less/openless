//! Noninteractive feedback on the existing shared capsule surface.
use openless_core::{
    shared_types::{default_capsule_sensitivity, UserPreferences},
    CapsulePayload, CapsuleState, CapsuleStyle, DictationInsertStatus, DictationPhase,
    DictationResult, DictationStateSnapshot, VoiceActivationPhase, VoiceActivationStateSnapshot,
};

pub const CAPSULE_AUTO_HIDE_DELAY_MS: u64 = 2000;

/// Sync entering WebView capsule frames with latest style and sensitivity preferences.
pub fn apply_entering_capsule_preferences(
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

pub fn core_capsule_hide_delay(state: CapsuleState) -> Option<u64> {
    match state {
        CapsuleState::Done | CapsuleState::Error => Some(CAPSULE_AUTO_HIDE_DELAY_MS),
        CapsuleState::Cancelled => Some(0),
        _ => None,
    }
}

pub fn dictation_completion_payload(
    result: &DictationResult,
    current: &DictationStateSnapshot,
    style: CapsuleStyle,
) -> Option<CapsulePayload> {
    // The event can arrive after its session reset, but must never reclaim a
    // successor's capsule while that successor is still starting or recording.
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
pub struct VoiceActivationFeedback {
    pending: Option<(bool, u64)>,
}

impl VoiceActivationFeedback {
    pub fn request(&mut self, intent: Option<(bool, u64)>) {
        self.pending = intent;
    }

    pub fn complete(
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

pub fn can_present_feedback(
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

pub fn voice_activation_payload(enabled: bool, style: CapsuleStyle) -> CapsulePayload {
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
