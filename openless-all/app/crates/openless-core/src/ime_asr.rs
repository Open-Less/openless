//! Full-audio, bounded cloud -> local ASR fallback for Android/HarmonyOS.
//! This state machine never writes to an editor, retries a HostWrite, starts a task or uploads.
//! Hosts serialize it with ImeTransaction, enforce cancellation and execute each attempt once.

use serde::{Deserialize, Serialize};
use std::sync::Arc;
use zeroize::Zeroizing;

use crate::ime_transaction::{FieldKind, ImeTransaction, Phase as TxPhase, Scope};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backend {
    Cloud,
    Local,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Recording,
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidState,
    InvalidToken,
    InvalidLimits,
    AudioLimit,
    EmptyAudio,
    TextLimit,
    PrivacyDenied,
    StaleScope,
    HostBusy,
}

/// Must be supplied from CURRENT user/network permission on each dispatch/completion.
/// Restricted/unknown editors default to no speech; local-only speech requires explicit opt-in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Access {
    pub cloud_consent: bool,
    pub local_enabled: bool,
    pub sensitive_local_opt_in: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttemptToken {
    recording_id: u64,
    scope: Scope,
    attempt: u8,
    backend: Backend,
}
impl AttemptToken {
    pub fn backend(self) -> Backend {
        self.backend
    }
    pub fn attempt(self) -> u8 {
        self.attempt
    }
    pub fn scope(self) -> Scope {
        self.scope
    }
}

/// One-shot authorization, not Clone. The same immutable complete PCM allocation is shared
/// across fallback attempts; its last owner zeroizes it on drop. A host must release grants
/// after completion/cancellation; Core cannot revoke bytes already handed to a task/server.
pub struct AsrAttempt {
    token: AttemptToken,
    sample_rate: u32,
    audio: Arc<Zeroizing<Vec<i16>>>,
}
impl AsrAttempt {
    pub fn token(&self) -> AttemptToken {
        self.token
    }
    pub fn samples(&self) -> &[i16] {
        &self.audio
    }
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
}

/// Successful, one-shot ASR result, NOT a document write authorization.
pub struct Transcript {
    scope: Scope,
    text: String,
}
impl Transcript {
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn scope(&self) -> Scope {
        self.scope
    }

    /// Install only as NEW LOCAL raw composition. Never automatically commit it to the host.
    /// A manual edit, cursor move, focus change or successful host ack invalidates this result.
    pub fn install(self, ime: &mut ImeTransaction) -> Result<Scope, Error> {
        validate_scope(self.scope, ime)?;
        let anchor = ime.replace_anchor();
        let (before, after) = ime
            .context()
            .map(|(b, a)| (b.to_owned(), a.to_owned()))
            .unwrap_or_default();
        ime.refresh(anchor.start..anchor.end, &self.text, &before, &after)
            .map_err(|_| Error::InvalidState)
    }
}

pub enum Completion {
    RetryLocal(AsrAttempt),
    Ready(Transcript),
    Failed,
}

pub enum Recognition {
    Final(String),
    /// Network error, timeout, stream failure or partial-only result. Never publish partials.
    Failed,
}

/// Keep ONE active recording per IME actor; cancel the old instance before replacing it.
/// A recording_id must be unique for the whole IME session while callbacks may be outstanding.
/// PCM is mono i16 at a fixed rate; no resampling, VAD truncation, ring buffer or partial flush.
/// Capture starts here BEFORE any cloud upload. Overflow discards the ENTIRE recording.
pub struct AsrRecording {
    id: u64,
    scope: Scope,
    sample_rate: u32,
    max_samples: usize,
    capture: Zeroizing<Vec<i16>>,
    audio: Option<Arc<Zeroizing<Vec<i16>>>>,
    running: Option<AttemptToken>,
    phase: Phase,
}

impl AsrRecording {
    /// Hard memory ceiling; each recording is also capped to 60 seconds at its sample rate.
    pub const MAX_SAMPLES: usize = 48_000 * 60;
    pub const MAX_TRANSCRIPT_SCALARS: usize = 4096;

    pub fn new(
        id: u64,
        ime: &ImeTransaction,
        sample_rate: u32,
        max_samples: usize,
        access: Access,
    ) -> Result<Self, Error> {
        validate_scope(ime.scope(), ime)?;
        if !(8_000..=48_000).contains(&sample_rate)
            || max_samples == 0
            || max_samples > Self::MAX_SAMPLES
            || max_samples > sample_rate as usize * 60
        {
            return Err(Error::InvalidLimits);
        }
        if !allowed(Backend::Cloud, ime, access) && !allowed(Backend::Local, ime, access) {
            return Err(Error::PrivacyDenied);
        }
        Ok(Self {
            id,
            scope: ime.scope(),
            sample_rate,
            max_samples,
            capture: Zeroizing::new(Vec::new()),
            audio: None,
            running: None,
            phase: Phase::Recording,
        })
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }
    pub fn retained_samples(&self) -> usize {
        self.audio
            .as_ref()
            .map_or(self.capture.len(), |audio| audio.len())
    }

    /// Call for EVERY PCM chunk from the start of recording. The host must not drop early
    /// chunks before this call; a bounded complete recording is required for local fallback.
    pub fn push(&mut self, ime: &ImeTransaction, samples: &[i16]) -> Result<(), Error> {
        if self.phase != Phase::Recording {
            return Err(Error::InvalidState);
        }
        self.check(ime)?;
        if samples.len() > self.max_samples - self.capture.len() {
            self.clear(Phase::Failed);
            return Err(Error::AudioLimit);
        }
        // Exact growth prevents Vec's exponential capacity from exceeding the configured bound.
        self.capture.reserve_exact(samples.len());
        self.capture.extend_from_slice(samples);
        Ok(())
    }

    /// Seal capture before dispatch. Cloud is chosen only after CURRENT privacy/consent check.
    /// Local-only sensitive speech never creates a cloud authorization in the first place.
    pub fn start(&mut self, ime: &ImeTransaction, access: Access) -> Result<AsrAttempt, Error> {
        if self.phase != Phase::Recording {
            return Err(Error::InvalidState);
        }
        self.check(ime)?;
        let backend = if allowed(Backend::Cloud, ime, access) {
            Backend::Cloud
        } else if allowed(Backend::Local, ime, access) {
            Backend::Local
        } else {
            self.clear(Phase::Cancelled);
            return Err(Error::PrivacyDenied);
        };
        if self.capture.is_empty() {
            self.clear(Phase::Failed);
            return Err(Error::EmptyAudio);
        }
        self.audio = Some(Arc::new(std::mem::replace(
            &mut self.capture,
            Zeroizing::new(Vec::new()),
        )));
        Ok(self.dispatch(backend, 1))
    }

    /// Only the exact running attempt can finish. Cloud failures MAY create exactly one
    /// local attempt using the original FULL PCM, never a suffix of a streaming buffer.
    pub fn complete(
        &mut self,
        ime: &ImeTransaction,
        access: Access,
        token: AttemptToken,
        result: Recognition,
    ) -> Result<Completion, Error> {
        self.validate_attempt(ime, access, token)?;
        if let Recognition::Final(text) = result {
            // Bound inspection before trim, including pathological whitespace-only responses.
            if text.chars().take(Self::MAX_TRANSCRIPT_SCALARS + 1).count()
                > Self::MAX_TRANSCRIPT_SCALARS
            {
                self.clear(Phase::Failed);
                return Err(Error::TextLimit);
            }
            if !text.trim().is_empty() {
                self.clear(Phase::Completed);
                return Ok(Completion::Ready(Transcript {
                    scope: self.scope,
                    text,
                }));
            }
        }
        if token.backend == Backend::Cloud && allowed(Backend::Local, ime, access) {
            Ok(Completion::RetryLocal(self.dispatch(Backend::Local, 2)))
        } else {
            self.clear(Phase::Failed);
            Ok(Completion::Failed)
        }
    }

    /// Revalidate again on the serialized actor immediately BEFORE the host hands audio to
    /// a provider, not merely when a task is enqueued. Cancelled/superseded grants cannot run.
    /// Hosts must still cancel in-flight provider work; Core cannot retract an existing upload.
    pub fn validate_attempt(
        &mut self,
        ime: &ImeTransaction,
        access: Access,
        token: AttemptToken,
    ) -> Result<(), Error> {
        if self.phase != Phase::Running {
            return Err(Error::InvalidState);
        }
        if self.running != Some(token) {
            return Err(Error::InvalidToken);
        }
        self.check(ime)?;
        if !allowed(token.backend, ime, access) {
            self.clear(Phase::Cancelled);
            return Err(Error::PrivacyDenied);
        }
        Ok(())
    }

    /// Host calls immediately on cancellation, manual input/edit, focus/policy change or clear;
    /// also cancel/release host tasks and grants. Delayed callbacks cannot resurrect the state.
    pub fn cancel(&mut self) {
        self.clear(Phase::Cancelled);
    }

    fn check(&mut self, ime: &ImeTransaction) -> Result<(), Error> {
        if let Err(error) = validate_scope(self.scope, ime) {
            self.clear(Phase::Cancelled);
            Err(error)
        } else {
            Ok(())
        }
    }
    fn clear(&mut self, phase: Phase) {
        self.capture = Zeroizing::new(Vec::new());
        self.audio = None;
        self.running = None;
        self.phase = phase;
    }
    fn dispatch(&mut self, backend: Backend, attempt: u8) -> AsrAttempt {
        let token = AttemptToken {
            recording_id: self.id,
            scope: self.scope,
            attempt,
            backend,
        };
        self.running = Some(token);
        self.phase = Phase::Running;
        AsrAttempt {
            token,
            sample_rate: self.sample_rate,
            audio: Arc::clone(self.audio.as_ref().expect("sealed audio")),
        }
    }
}

fn validate_scope(scope: Scope, ime: &ImeTransaction) -> Result<(), Error> {
    if scope != ime.scope() || ime.snapshot().is_none() {
        return Err(Error::StaleScope);
    }
    if matches!(
        ime.phase(),
        TxPhase::PendingCommit | TxPhase::HostWrite | TxPhase::Retryable | TxPhase::OutcomeUnknown
    ) {
        return Err(Error::HostBusy);
    }
    Ok(())
}
fn allowed(backend: Backend, ime: &ImeTransaction, access: Access) -> bool {
    let normal = ime.policy().field == FieldKind::Normal;
    match backend {
        Backend::Cloud => normal && access.cloud_consent,
        Backend::Local => access.local_enabled && (normal || access.sensitive_local_opt_in),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ime_transaction::{
        CandidateId, Dispatch, PrivacyPolicy, SessionId, Target, WriteResult,
    };

    fn access() -> Access {
        Access {
            cloud_consent: true,
            local_enabled: true,
            sensitive_local_opt_in: false,
        }
    }
    fn editor(field: FieldKind) -> ImeTransaction {
        let mut ime = ImeTransaction::new(SessionId(42));
        ime.enter_editor(
            PrivacyPolicy {
                field,
                allow_personalization: true,
            },
            Target::Verified,
        )
        .unwrap();
        ime.refresh(4..8, "", "", "").unwrap();
        ime
    }
    fn recording(ime: &ImeTransaction, id: u64) -> AsrRecording {
        AsrRecording::new(id, ime, 16000, 16000, access()).unwrap()
    }
    fn ready(completion: Completion) -> Transcript {
        match completion {
            Completion::Ready(text) => text,
            _ => panic!("expected transcript"),
        }
    }

    #[test]
    fn cloud_failure_reuses_identical_complete_audio_then_installs_only_local_composition() {
        let mut ime = editor(FieldKind::Normal);
        let mut recording = recording(&ime, 1);
        recording.push(&ime, &[1, 2, 3]).unwrap();
        recording.push(&ime, &[4, 5]).unwrap();
        let cloud = recording.start(&ime, access()).unwrap();
        assert_eq!(cloud.token().backend(), Backend::Cloud);
        assert_eq!(cloud.samples(), &[1, 2, 3, 4, 5]);
        let audio_lifetime = Arc::downgrade(&cloud.audio);
        let Completion::RetryLocal(local) = recording
            .complete(&ime, access(), cloud.token(), Recognition::Failed)
            .unwrap()
        else {
            panic!()
        };
        assert!(Arc::ptr_eq(&cloud.audio, &local.audio));
        assert_eq!(local.samples(), &[1, 2, 3, 4, 5]);
        assert_eq!(local.token().attempt(), 2);
        assert_eq!(local.sample_rate(), 16000);
        assert!(matches!(
            recording.complete(
                &ime,
                access(),
                cloud.token(),
                Recognition::Final("late".into())
            ),
            Err(Error::InvalidToken)
        ));
        let transcript = ready(
            recording
                .complete(
                    &ime,
                    access(),
                    local.token(),
                    Recognition::Final("用 Docker 部署".into()),
                )
                .unwrap(),
        );
        assert_eq!(recording.retained_samples(), 0);
        assert_eq!(recording.phase(), Phase::Completed);
        // Core released its owner; host grants must also be released to zeroize the PCM.
        assert_eq!(audio_lifetime.strong_count(), 2);
        let local_token = local.token();
        drop(cloud);
        drop(local);
        assert!(audio_lifetime.upgrade().is_none());
        assert!(matches!(
            recording.complete(
                &ime,
                access(),
                local_token,
                Recognition::Final("duplicate".into())
            ),
            Err(Error::InvalidState)
        ));
        assert!(ime.snapshot().unwrap().raw().text().is_empty());
        transcript.install(&mut ime).unwrap();
        assert_eq!(ime.snapshot().unwrap().raw().text(), "用 Docker 部署");
        assert!(!matches!(
            ime.phase(),
            TxPhase::PendingCommit | TxPhase::HostWrite
        ));
        assert!(ime.take_learning().is_none());
        // Only a fresh, explicit user commit can create ONE host write; ASR attempt is not it.
        let lock = ime
            .press(ime.snapshot().unwrap().candidate_revision(), CandidateId(0))
            .unwrap();
        ime.pending_commit(lock).unwrap();
        let Dispatch::Write(w) = ime
            .host_write(ime.scope(), ime.replace_anchor(), Target::Verified)
            .unwrap()
        else {
            panic!()
        };
        ime.ack(w.token, WriteResult::OutcomeUnknown).unwrap();
        assert!(matches!(
            AsrRecording::new(2, &ime, 16000, 10, access()),
            Err(Error::HostBusy)
        ));
    }

    #[test]
    fn password_and_unknown_fields_issue_zero_cloud_grants() {
        let mut uploads = 0;
        for field in [FieldKind::Password, FieldKind::Unknown] {
            let ime = editor(field);
            assert!(matches!(
                AsrRecording::new(1, &ime, 16000, 10, access()),
                Err(Error::PrivacyDenied)
            ));
            let local_access = Access {
                sensitive_local_opt_in: true,
                ..access()
            };
            let mut rec = AsrRecording::new(2, &ime, 16000, 10, local_access).unwrap();
            rec.push(&ime, &[7, 8, 9]).unwrap();
            let attempt = rec.start(&ime, local_access).unwrap();
            if attempt.token().backend() == Backend::Cloud {
                uploads += 1;
            }
            assert_eq!(attempt.token().backend(), Backend::Local);
            assert!(matches!(
                rec.complete(&ime, local_access, attempt.token(), Recognition::Failed),
                Ok(Completion::Failed)
            ));
            assert_eq!(rec.retained_samples(), 0);
        }
        assert_eq!(uploads, 0);
    }

    #[test]
    fn edits_focus_changes_and_rejected_refresh_drop_fallback_without_dispatch() {
        for event in 0..4 {
            let mut ime = editor(FieldKind::Normal);
            let mut rec = recording(&ime, 1);
            rec.push(&ime, &[1, 2]).unwrap();
            let cloud = rec.start(&ime, access()).unwrap();
            match event {
                0 => {
                    ime.refresh(9..9, "manual", "", "").unwrap();
                }
                1 => {
                    ime.enter_editor(
                        PrivacyPolicy {
                            field: FieldKind::Password,
                            allow_personalization: false,
                        },
                        Target::Verified,
                    )
                    .unwrap();
                }
                2 => {
                    ime.enter_editor(ime.policy(), Target::Verified).unwrap();
                    ime.refresh(4..8, "", "", "").unwrap();
                }
                _ => {
                    assert!(ime
                        .refresh(std::ops::Range { start: 9, end: 1 }, "", "", "")
                        .is_err());
                }
            }
            assert!(matches!(
                rec.complete(&ime, access(), cloud.token(), Recognition::Failed),
                Err(Error::StaleScope)
            ));
            assert_eq!(rec.phase(), Phase::Cancelled);
            assert_eq!(rec.retained_samples(), 0);
        }
    }

    #[test]
    fn ready_result_cannot_replace_a_manually_edited_anchor() {
        let mut ime = editor(FieldKind::Normal);
        let mut rec = recording(&ime, 1);
        rec.push(&ime, &[1]).unwrap();
        let a = rec.start(&ime, access()).unwrap();
        let text = ready(
            rec.complete(&ime, access(), a.token(), Recognition::Final("old".into()))
                .unwrap(),
        );
        ime.refresh(20..20, "user edit", "", "").unwrap();
        assert_eq!(text.install(&mut ime), Err(Error::StaleScope));
        assert_eq!(ime.snapshot().unwrap().raw().text(), "user edit");
    }

    #[test]
    fn bounded_capture_overflow_never_uploads_a_truncated_recording() {
        let ime = editor(FieldKind::Normal);
        let mut rec = AsrRecording::new(1, &ime, 16000, 4, access()).unwrap();
        rec.push(&ime, &[1, 2]).unwrap();
        rec.push(&ime, &[3, 4]).unwrap();
        assert_eq!(rec.retained_samples(), 4);
        assert_eq!(rec.push(&ime, &[5]), Err(Error::AudioLimit));
        assert_eq!(rec.retained_samples(), 0);
        assert!(matches!(
            rec.start(&ime, access()),
            Err(Error::InvalidState)
        ));
        let mut rec = recording(&ime, 2);
        assert!(matches!(rec.start(&ime, access()), Err(Error::EmptyAudio)));
        for (rate, limit) in [
            (0, 4),
            (96000, 4),
            (16000, 0),
            (16000, AsrRecording::MAX_SAMPLES + 1),
            (16000, 16000 * 60 + 1),
        ] {
            assert!(matches!(
                AsrRecording::new(3, &ime, rate, limit, access()),
                Err(Error::InvalidLimits)
            ));
        }
    }

    #[test]
    fn consent_is_checked_before_dispatch_and_local_fallback_is_bounded_to_one_attempt() {
        let ime = editor(FieldKind::Normal);
        let mut rec = recording(&ime, 1);
        rec.push(&ime, &[1]).unwrap();
        assert!(matches!(
            rec.start(&ime, Access::default()),
            Err(Error::PrivacyDenied)
        ));
        assert_eq!(rec.retained_samples(), 0);
        let mut rec = recording(&ime, 2);
        rec.push(&ime, &[1]).unwrap();
        let cloud = rec.start(&ime, access()).unwrap();
        let no_local = Access {
            local_enabled: false,
            ..access()
        };
        assert!(matches!(
            rec.complete(&ime, no_local, cloud.token(), Recognition::Failed),
            Ok(Completion::Failed)
        ));
        assert_eq!(rec.retained_samples(), 0);
        let mut rec = recording(&ime, 3);
        rec.push(&ime, &[1]).unwrap();
        let cloud = rec.start(&ime, access()).unwrap();
        let Completion::RetryLocal(local) = rec
            .complete(
                &ime,
                access(),
                cloud.token(),
                Recognition::Final(String::new()),
            )
            .unwrap()
        else {
            panic!()
        };
        assert!(matches!(
            rec.complete(&ime, access(), local.token(), Recognition::Failed),
            Ok(Completion::Failed)
        ));
        assert_eq!(rec.retained_samples(), 0);
        assert!(matches!(
            rec.complete(&ime, access(), local.token(), Recognition::Failed),
            Err(Error::InvalidState)
        ));
    }

    #[test]
    fn cancellation_mismatched_tokens_and_text_bounds_are_fail_closed() {
        let mut ime = editor(FieldKind::Normal);
        let mut one = recording(&ime, 1);
        let mut two = recording(&ime, 2);
        one.push(&ime, &[1]).unwrap();
        two.push(&ime, &[2]).unwrap();
        let a = one.start(&ime, access()).unwrap();
        let b = two.start(&ime, access()).unwrap();
        assert!(matches!(
            one.complete(&ime, access(), b.token(), Recognition::Failed),
            Err(Error::InvalidToken)
        ));
        one.cancel();
        assert_eq!(one.retained_samples(), 0);
        assert!(matches!(
            one.complete(&ime, access(), a.token(), Recognition::Failed),
            Err(Error::InvalidState)
        ));
        assert!(matches!(
            two.complete(
                &ime,
                access(),
                b.token(),
                Recognition::Final("a".repeat(4097))
            ),
            Err(Error::TextLimit)
        ));
        assert_eq!(two.retained_samples(), 0);
        let mut rec = recording(&ime, 3);
        ime.refresh(0..0, "manual", "", "").unwrap();
        assert_eq!(rec.push(&ime, &[1]), Err(Error::StaleScope));
    }

    #[test]
    fn response_bound_precedes_whitespace_handling_and_counts_unicode_scalars() {
        let ime = editor(FieldKind::Normal);
        for (id, text) in [(1, " ".repeat(4097)), (2, "界".repeat(4097))] {
            let mut rec = recording(&ime, id);
            rec.push(&ime, &[1]).unwrap();
            let attempt = rec.start(&ime, access()).unwrap();
            assert!(matches!(
                rec.complete(&ime, access(), attempt.token(), Recognition::Final(text)),
                Err(Error::TextLimit)
            ));
            assert_eq!(rec.retained_samples(), 0);
        }
        let mut rec = recording(&ime, 3);
        rec.push(&ime, &[1]).unwrap();
        let attempt = rec.start(&ime, access()).unwrap();
        let text = ready(
            rec.complete(
                &ime,
                access(),
                attempt.token(),
                Recognition::Final("界".repeat(4096)),
            )
            .unwrap(),
        );
        assert_eq!(text.text().chars().count(), 4096);
    }

    #[test]
    fn delayed_dispatch_must_revalidate_before_upload_and_after_cancellation() {
        let mut uploads = 0;
        for event in 0..3 {
            let mut ime = editor(FieldKind::Normal);
            let mut rec = recording(&ime, 1);
            rec.push(&ime, &[1]).unwrap();
            let cloud = rec.start(&ime, access()).unwrap();
            let mut current_access = access();
            match event {
                0 => {
                    ime.enter_editor(
                        PrivacyPolicy {
                            field: FieldKind::Password,
                            allow_personalization: false,
                        },
                        Target::Verified,
                    )
                    .unwrap();
                }
                1 => current_access.cloud_consent = false,
                _ => rec.cancel(),
            }
            // Fake provider: enqueue is not upload authorization; recheck at actual dispatch.
            if rec
                .validate_attempt(&ime, current_access, cloud.token())
                .is_ok()
            {
                uploads += 1;
            }
            assert_eq!(rec.retained_samples(), 0);
        }
        assert_eq!(uploads, 0);
    }

    #[test]
    fn cloud_success_and_local_only_success_do_not_create_extra_attempts() {
        for cloud_enabled in [false, true] {
            let mut ime = editor(FieldKind::Normal);
            let access = Access {
                cloud_consent: cloud_enabled,
                ..access()
            };
            let mut rec = AsrRecording::new(1, &ime, 16000, 4, access).unwrap();
            rec.push(&ime, &[1, 2, 3, 4]).unwrap();
            let attempt = rec.start(&ime, access).unwrap();
            assert_eq!(
                attempt.token().backend(),
                if cloud_enabled {
                    Backend::Cloud
                } else {
                    Backend::Local
                }
            );
            assert_eq!(attempt.token().attempt(), 1);
            let text = ready(
                rec.complete(
                    &ime,
                    access,
                    attempt.token(),
                    Recognition::Final("原始转写".into()),
                )
                .unwrap(),
            );
            drop(attempt);
            assert_eq!(rec.retained_samples(), 0);
            text.install(&mut ime).unwrap();
            assert_eq!(ime.snapshot().unwrap().raw().text(), "原始转写");
            assert!(ime.take_learning().is_none());
        }
    }

    #[test]
    fn revoked_permissions_and_manual_edits_after_local_dispatch_drop_results() {
        for manual_edit in [false, true] {
            let mut ime = editor(FieldKind::Normal);
            let mut rec = recording(&ime, 1);
            rec.push(&ime, &[1]).unwrap();
            let cloud = rec.start(&ime, access()).unwrap();
            let Completion::RetryLocal(local) = rec
                .complete(&ime, access(), cloud.token(), Recognition::Failed)
                .unwrap()
            else {
                panic!()
            };
            let mut current_access = access();
            if manual_edit {
                ime.refresh(30..30, "manual", "", "").unwrap();
            } else {
                current_access.local_enabled = false;
            }
            assert!(matches!(
                rec.complete(
                    &ime,
                    current_access,
                    local.token(),
                    Recognition::Final("old".into())
                ),
                Err(Error::PrivacyDenied | Error::StaleScope)
            ));
            assert_eq!(rec.phase(), Phase::Cancelled);
            assert_eq!(rec.retained_samples(), 0);
        }
        let ime = editor(FieldKind::Normal);
        let mut rec = recording(&ime, 2);
        rec.push(&ime, &[1]).unwrap();
        let cloud = rec.start(&ime, access()).unwrap();
        assert!(matches!(
            rec.complete(
                &ime,
                Access {
                    cloud_consent: false,
                    ..access()
                },
                cloud.token(),
                Recognition::Failed
            ),
            Err(Error::PrivacyDenied)
        ));
        assert_eq!(rec.retained_samples(), 0);
    }

    #[test]
    fn a_pending_host_commit_blocks_asr_fallback_instead_of_retrying_the_write() {
        let mut ime = editor(FieldKind::Normal);
        ime.refresh(4..8, "manual", "", "").unwrap();
        let mut rec = recording(&ime, 1);
        rec.push(&ime, &[1]).unwrap();
        let cloud = rec.start(&ime, access()).unwrap();
        let lock = ime
            .preferred_press(ime.snapshot().unwrap().candidate_revision())
            .unwrap();
        ime.pending_commit(lock).unwrap();
        assert!(matches!(
            rec.complete(&ime, access(), cloud.token(), Recognition::Failed),
            Err(Error::HostBusy)
        ));
        assert_eq!(ime.phase(), TxPhase::PendingCommit);
        assert_eq!(rec.retained_samples(), 0);
        let Dispatch::Write(write) = ime
            .host_write(ime.scope(), ime.replace_anchor(), Target::Verified)
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(write.text(), "manual");
        assert_eq!(write.token.attempt, 1);
    }

    #[test]
    fn deterministic_1000_recording_fallback_edit_sequences() {
        let mut ready_count = 0;
        let mut stale_count = 0;
        for n in 0..1000 {
            let mut ime = editor(FieldKind::Normal);
            let mut rec = recording(&ime, n);
            rec.push(&ime, &[1, 2, 3]).unwrap();
            rec.push(&ime, &[4, 5, 6]).unwrap();
            let cloud = rec.start(&ime, access()).unwrap();
            if n % 5 == 0 {
                ime.refresh(0..0, "manual", "", "").unwrap();
            }
            match rec.complete(&ime, access(), cloud.token(), Recognition::Failed) {
                Err(Error::StaleScope) => stale_count += 1,
                Ok(Completion::RetryLocal(local)) => {
                    assert_eq!(local.samples(), &[1, 2, 3, 4, 5, 6]);
                    let text = ready(
                        rec.complete(
                            &ime,
                            access(),
                            local.token(),
                            Recognition::Final("完整音频".into()),
                        )
                        .unwrap(),
                    );
                    text.install(&mut ime).unwrap();
                    ready_count += 1;
                }
                _ => panic!(),
            }
            assert_eq!(rec.retained_samples(), 0);
            assert!(!matches!(ime.phase(), TxPhase::HostWrite));
        }
        assert_eq!((ready_count, stale_count), (800, 200));
    }
}
