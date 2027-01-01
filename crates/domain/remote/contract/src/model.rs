use openless_credentials_contract::ProtectedInput;
use openless_values::{AudioFrame, DeviceId, MonotonicTick, OperationId, SequenceNo, SessionId};

pub struct PairingAttempt {
    pub operation: OperationId,
    pub peer: DeviceId,
    pub pin: ProtectedInput,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairingDecision {
    Accepted,
    Rejected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemoteSession {
    pub peer: DeviceId,
    pub session: SessionId,
}

/// AudioFrame.sequence is the sole ordering key within a remote session.
pub enum RemoteInput {
    Pair(PairingAttempt),
    Start(RemoteSession),
    Audio {
        source: RemoteSession,
        frame: AudioFrame,
    },
    End {
        source: RemoteSession,
        next_sequence: SequenceNo,
    },
    Disconnected(DeviceId),
}

pub enum RemoteReply {
    Pairing {
        operation: OperationId,
        decision: PairingDecision,
    },
    Acknowledge {
        source: RemoteSession,
        next_sequence: SequenceNo,
    },
    Disconnect(DeviceId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteError {
    TransportUnavailable,
    InvalidFrame,
    SessionExpired,
    AuthenticationUnavailable,
    RateLimited,
}

pub enum RemoteCommand {
    EnablePairing {
        pin: ProtectedInput,
        expires_at: MonotonicTick,
    },
    DisablePairing,
    Disconnect(DeviceId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteState {
    Offline,
    Pairing {
        expires_at: MonotonicTick,
    },
    Paired(DeviceId),
    Streaming {
        source: RemoteSession,
        next_sequence: SequenceNo,
    },
}
