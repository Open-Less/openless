use openless_credentials_contract::ProtectedInput;
use openless_values::{AudioFrame, DeviceId, MonotonicTick, OperationId, SequenceNo, SessionId};

pub struct PairingAttempt {
    pub operation: OperationId,
    pub peer: DeviceId,
    /// The transport supplies the observed address independently of the browser credential.
    pub origin: Option<std::net::IpAddr>,
    pub pin: ProtectedInput,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairingDecision {
    Accepted,
    Rejected,
    Locked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemoteSession {
    pub peer: DeviceId,
    pub session: SessionId,
}

/// AudioFrame.sequence is the sole ordering key within a remote session.
pub enum RemoteInput {
    Pair(PairingAttempt),
    /// Only emitted after the transport authenticates a saved, unexpired credential.
    Resume {
        operation: OperationId,
        peer: DeviceId,
    },
    Cancel(RemoteSession),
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
    /// Private response, scoped to the original authenticated connection.
    Completed {
        source: RemoteSession,
        text: String,
        inserted: bool,
    },
    Failed(RemoteSession),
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RemoteMode {
    #[default]
    Toggle,
    Hold,
}
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct RemoteConfig {
    pub enabled: bool,
    pub port: u16,
    pub mode: RemoteMode,
    pub revoked: Vec<DeviceId>,
}
impl Default for RemoteConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            port: 8765,
            mode: RemoteMode::Toggle,
            revoked: Vec::new(),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteDevice {
    pub id: DeviceId,
    pub name: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteService {
    pub running: bool,
    pub urls: Vec<String>,
    pub fingerprint: Option<String>,
    pub devices: Vec<RemoteDevice>,
}
pub enum RemoteCommand {
    ForgetAll,
    Configure(RemoteConfig),
    Restart,
    Revoke(DeviceId),
    BeginPairing(ProtectedInput),
    EnablePairing {
        generation: openless_values::Generation,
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
        generation: openless_values::Generation,
        expires_at: MonotonicTick,
    },
    Paired(DeviceId),
    Streaming {
        source: RemoteSession,
        next_sequence: SequenceNo,
    },
}
