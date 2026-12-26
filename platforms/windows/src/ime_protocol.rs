//! Portable wire constants, payload encoders, monotonic submit token sequence,
//! and reply classification for the Windows OpenLess TSF `WM_COPYDATA` protocol.

use std::sync::atomic::{AtomicU32, Ordering};

pub const OPENLESS_IME_MESSAGE_WINDOW_CLASS: &str = "OpenLessImeMessageWindow";

pub const IME_COPYDATA_SUBMIT: usize = 0x4F4C_5332;
pub const IME_COPYDATA_QUERY: usize = 0x4F4C_5131;
pub const IME_COPYDATA_UPDATE: usize = 0x4F4C_5531;
pub const IME_COPYDATA_FINISH: usize = 0x4F4C_4631;
pub const IME_COPYDATA_CANCEL: usize = 0x4F4C_4331;
pub const IME_COPYDATA_VERSION: usize = 0x4F4C_5631;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ImeSubmitOp {
    #[default]
    Commit,
    Update,
    Finish,
    Cancel,
}

impl ImeSubmitOp {
    pub fn copydata_tag(self) -> usize {
        match self {
            Self::Commit => IME_COPYDATA_SUBMIT,
            Self::Update => IME_COPYDATA_UPDATE,
            Self::Finish => IME_COPYDATA_FINISH,
            Self::Cancel => IME_COPYDATA_CANCEL,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Commit => "commit",
            Self::Update => "update",
            Self::Finish => "finish",
            Self::Cancel => "cancel",
        }
    }
}

pub const IME_MAX_SUBMIT_BYTES: usize = 0x0010_0000;

pub const IME_STATUS_ACCEPTED: u32 = 0x4F4C_0001;
pub const IME_STATUS_PENDING: u32 = 0x4F4C_0002;
pub const IME_STATUS_COMMITTED: u32 = 0x4F4C_0003;
pub const IME_STATUS_UNKNOWN_TOKEN: u32 = 0x4F4C_0004;
pub const IME_STATUS_BAD_REQUEST: u32 = 0x4F4C_0005;
pub const IME_STATUS_NOT_DISPATCHED: u32 = 0x4F4C_0006;
pub const IME_STATUS_COMPOSITION_CONFLICT: u32 = 0x4F4C_0007;
pub const IME_STATUS_COMPOSITION_RECOVERY_REQUIRED: u32 = 0x4F4C_0008;
pub const IME_STATUS_BUSY: u32 = 0x4F4C_0009;
pub const IME_STATUS_PROTOCOL_VERSION: u32 = 0x4F4C_000B;

#[cfg(test)]
const HRESULT_TIMEOUT: u32 = 0x8007_05B4;
#[cfg(test)]
const HRESULT_CANCELLED: u32 = 0x8007_04C7;
#[cfg(test)]
const HRESULT_OPERATION_ABORTED: u32 = 0x8007_03E3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImeSubmitStatus {
    Committed,
    NotDispatched,
    CompositionConflict,
    CompositionRecoveryRequired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmitAck {
    Accepted,
    Busy,
    BadRequest,
    NotDispatched,
    Ambiguous(u32),
}

impl SubmitAck {
    pub fn diagnostic_label(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Busy => "busy",
            Self::BadRequest => "bad_request",
            Self::NotDispatched => "not_dispatched",
            Self::Ambiguous(_) => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryReply {
    Pending,
    Status(ImeSubmitStatus),
    OutcomeUnknown(u32),
}

pub fn is_failed_hresult(reply: u32) -> bool {
    reply & 0x8000_0000 != 0
}

pub fn classify_protocol_probe(reply: u32) -> bool {
    reply == IME_STATUS_PROTOCOL_VERSION
}

pub fn classify_submit_ack(reply: u32) -> SubmitAck {
    match reply {
        IME_STATUS_ACCEPTED => SubmitAck::Accepted,
        IME_STATUS_BUSY => SubmitAck::Busy,
        IME_STATUS_BAD_REQUEST => SubmitAck::BadRequest,
        IME_STATUS_NOT_DISPATCHED => SubmitAck::NotDispatched,
        other => SubmitAck::Ambiguous(other),
    }
}

/// Retry the identical token only after the service explicitly declined
/// it without dispatch. A timeout, ambiguous reply or lost client must
/// never trigger a second submit.
pub fn submit_when_ready<E>(
    mut send: impl FnMut() -> Result<u32, E>,
    mut wait_for_slot: impl FnMut() -> bool,
) -> Result<u32, E> {
    loop {
        let reply = send()?;
        if classify_submit_ack(reply) != SubmitAck::Busy || !wait_for_slot() {
            return Ok(reply);
        }
    }
}

pub fn classify_query_reply(reply: u32) -> QueryReply {
    match reply {
        IME_STATUS_PENDING => QueryReply::Pending,
        IME_STATUS_COMMITTED => QueryReply::Status(ImeSubmitStatus::Committed),
        IME_STATUS_NOT_DISPATCHED => QueryReply::Status(ImeSubmitStatus::NotDispatched),
        IME_STATUS_COMPOSITION_CONFLICT => QueryReply::Status(ImeSubmitStatus::CompositionConflict),
        IME_STATUS_COMPOSITION_RECOVERY_REQUIRED => {
            QueryReply::Status(ImeSubmitStatus::CompositionRecoveryRequired)
        }
        other => QueryReply::OutcomeUnknown(other),
    }
}

fn next_submit_token_from(sequence: &AtomicU32) -> u32 {
    loop {
        let token = sequence.fetch_add(1, Ordering::Relaxed);
        if token != 0 {
            return token;
        }
    }
}

pub fn next_submit_token() -> u32 {
    static SEQUENCE: AtomicU32 = AtomicU32::new(1);
    next_submit_token_from(&SEQUENCE)
}

pub fn encode_commit_submit_payload(
    token: u32,
    sender_process: u32,
    target_window: u64,
    text: &str,
) -> Vec<u8> {
    let mut payload = Vec::with_capacity(16 + text.len() * 2);
    payload.extend_from_slice(&token.to_le_bytes());
    payload.extend_from_slice(&sender_process.to_le_bytes());
    payload.extend_from_slice(&target_window.to_le_bytes());
    for unit in text.encode_utf16() {
        payload.extend_from_slice(&unit.to_le_bytes());
    }
    payload
}

pub fn encode_composition_submit_payload(
    token: u32,
    owner: u32,
    sender_process: u32,
    target_window: u64,
    text: &str,
) -> Vec<u8> {
    let mut payload = Vec::with_capacity(20 + text.len() * 2);
    payload.extend_from_slice(&token.to_le_bytes());
    payload.extend_from_slice(&owner.to_le_bytes());
    payload.extend_from_slice(&sender_process.to_le_bytes());
    payload.extend_from_slice(&target_window.to_le_bytes());
    for unit in text.encode_utf16() {
        payload.extend_from_slice(&unit.to_le_bytes());
    }
    payload
}

pub fn encode_query_payload(token: u32, composition_process_id: u32) -> [u8; 8] {
    let mut payload = [0u8; 8];
    payload[..4].copy_from_slice(&token.to_le_bytes());
    payload[4..8].copy_from_slice(&composition_process_id.to_le_bytes());
    payload
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submission_retries_only_an_explicit_pre_dispatch_busy() {
        for reply in [
            Ok(IME_STATUS_ACCEPTED),
            Ok(IME_STATUS_NOT_DISPATCHED),
            Ok(IME_STATUS_BAD_REQUEST),
            Ok(0),
            Ok(HRESULT_TIMEOUT),
            Err("timeout"),
        ] {
            let mut responses = [Ok(IME_STATUS_BUSY), reply].into_iter();
            let mut waits = 0;
            let ack = submit_when_ready(
                || responses.next().unwrap(),
                || {
                    waits += 1;
                    true
                },
            );
            assert_eq!(ack, reply);
            assert_eq!(waits, 1);
            assert_eq!(responses.len(), 0);
        }
        let mut budget = 2;
        let mut sends = 0;
        let result = submit_when_ready(
            || {
                sends += 1;
                Ok::<_, ()>(IME_STATUS_BUSY)
            },
            || {
                budget -= 1;
                budget >= 0
            },
        );
        assert_eq!(result, Ok(IME_STATUS_BUSY));
        assert_eq!(sends, 3);
    }

    #[test]
    fn submit_payload_keeps_surrogate_pairs() {
        let payload = encode_commit_submit_payload(1, 2, 3, "\u{1F600}");
        assert_eq!(payload.len(), 16 + 4);
        assert_eq!(&payload[16..], &[0x3D, 0xD8, 0x00, 0xDE]);
    }

    #[test]
    fn commit_payload_carries_sender_process_and_focus_after_token() {
        assert_eq!(
            encode_commit_submit_payload(7, 9, 0x0102_0304_0506_0708, "A"),
            vec![7, 0, 0, 0, 9, 0, 0, 0, 8, 7, 6, 5, 4, 3, 2, 1, 0x41, 0x00]
        );
    }

    #[test]
    fn composition_payload_carries_a_stable_owner_after_the_query_token() {
        assert_eq!(
            encode_composition_submit_payload(7, 9, 11, 0x0102_0304_0506_0708, "A"),
            vec![7, 0, 0, 0, 9, 0, 0, 0, 11, 0, 0, 0, 8, 7, 6, 5, 4, 3, 2, 1, 0x41, 0x00]
        );
    }

    #[test]
    fn query_payload_is_eight_byte_le_token_then_process_id() {
        let payload = encode_query_payload(0x0403_0201, 0x0807_0605);
        assert_eq!(payload, [0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08]);
        assert_eq!(encode_query_payload(7, 9), [7, 0, 0, 0, 9, 0, 0, 0]);
    }

    #[test]
    fn submit_tokens_use_full_monotonic_u32_sequence_and_skip_zero() {
        let seq = AtomicU32::new(0);
        assert_eq!(next_submit_token_from(&seq), 1);
        assert_eq!(next_submit_token_from(&seq), 2);

        let high = AtomicU32::new(0x0001_FFFF);
        assert_eq!(next_submit_token_from(&high), 0x0001_FFFF);
        assert_eq!(next_submit_token_from(&high), 0x0002_0000);

        let wrap = AtomicU32::new(u32::MAX);
        assert_eq!(next_submit_token_from(&wrap), u32::MAX);
        assert_eq!(next_submit_token_from(&wrap), 1);
        assert_eq!(next_submit_token_from(&wrap), 2);
    }

    #[test]
    fn status_codes_never_look_like_failed_hresults() {
        for status in [
            IME_STATUS_ACCEPTED,
            IME_STATUS_PENDING,
            IME_STATUS_COMMITTED,
            IME_STATUS_UNKNOWN_TOKEN,
            IME_STATUS_BAD_REQUEST,
            IME_STATUS_NOT_DISPATCHED,
            IME_STATUS_COMPOSITION_CONFLICT,
            IME_STATUS_COMPOSITION_RECOVERY_REQUIRED,
            IME_STATUS_BUSY,
            IME_STATUS_PROTOCOL_VERSION,
        ] {
            assert_ne!(status, 0);
            assert!(!is_failed_hresult(status));
        }
        assert_eq!(IME_STATUS_BUSY, 0x4F4C_0009);
        assert_eq!(IME_STATUS_PROTOCOL_VERSION, 0x4F4C_000B);
        assert!(is_failed_hresult(0x8000_4005));
    }

    #[test]
    fn protocol_probe_accepts_only_current_revision() {
        assert!(classify_protocol_probe(IME_STATUS_PROTOCOL_VERSION));
        for reply in [
            0,
            0x4F4C_000A,
            IME_STATUS_BUSY,
            IME_STATUS_BAD_REQUEST,
            0x8000_4005,
        ] {
            assert!(!classify_protocol_probe(reply), "reply 0x{reply:08X}");
        }
    }

    #[test]
    fn submit_ack_distinguishes_accepted_busy_preflight_and_ambiguous_replies() {
        assert_eq!(
            classify_submit_ack(IME_STATUS_ACCEPTED),
            SubmitAck::Accepted
        );
        assert_eq!(classify_submit_ack(IME_STATUS_BUSY), SubmitAck::Busy);
        assert_eq!(
            classify_submit_ack(IME_STATUS_BAD_REQUEST),
            SubmitAck::BadRequest
        );
        assert_eq!(
            classify_submit_ack(IME_STATUS_NOT_DISPATCHED),
            SubmitAck::NotDispatched
        );
        for ambiguous in [
            0x8007_0005,
            0x8007_000E,
            0x8007_0578,
            0x8007_0718,
            0,
            IME_STATUS_PENDING,
            IME_STATUS_COMMITTED,
            IME_STATUS_UNKNOWN_TOKEN,
            IME_STATUS_COMPOSITION_CONFLICT,
            IME_STATUS_COMPOSITION_RECOVERY_REQUIRED,
            IME_STATUS_PROTOCOL_VERSION,
            0x8000_4005,
            HRESULT_TIMEOUT,
            HRESULT_CANCELLED,
            HRESULT_OPERATION_ABORTED,
            0x1234,
        ] {
            assert_eq!(
                classify_submit_ack(ambiguous),
                SubmitAck::Ambiguous(ambiguous),
                "reply 0x{ambiguous:08X}"
            );
        }
    }

    #[test]
    fn query_reply_keeps_statuses_distinct_and_treats_failures_as_unknown() {
        assert_eq!(
            classify_query_reply(IME_STATUS_PENDING),
            QueryReply::Pending
        );
        assert_eq!(
            classify_query_reply(IME_STATUS_COMMITTED),
            QueryReply::Status(ImeSubmitStatus::Committed)
        );
        assert_eq!(
            classify_query_reply(IME_STATUS_NOT_DISPATCHED),
            QueryReply::Status(ImeSubmitStatus::NotDispatched)
        );
        assert_eq!(
            classify_query_reply(IME_STATUS_COMPOSITION_CONFLICT),
            QueryReply::Status(ImeSubmitStatus::CompositionConflict)
        );
        assert_eq!(
            classify_query_reply(IME_STATUS_COMPOSITION_RECOVERY_REQUIRED),
            QueryReply::Status(ImeSubmitStatus::CompositionRecoveryRequired)
        );
        for unknown in [
            0,
            IME_STATUS_ACCEPTED,
            IME_STATUS_UNKNOWN_TOKEN,
            IME_STATUS_BAD_REQUEST,
            IME_STATUS_BUSY,
            IME_STATUS_PROTOCOL_VERSION,
            0x8000_4005,
            0x8007_000E,
            0x8007_0005,
            HRESULT_TIMEOUT,
            HRESULT_CANCELLED,
            HRESULT_OPERATION_ABORTED,
            0x1234,
        ] {
            assert_eq!(
                classify_query_reply(unknown),
                QueryReply::OutcomeUnknown(unknown),
                "reply 0x{unknown:08X}"
            );
        }
    }
}
