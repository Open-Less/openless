use openless_remote_contract::{RemoteError, RemoteInput, RemoteSession};
use openless_values::{AudioFrame, MonotonicTick, NormalizedPcm, SequenceNo};

const HEADER: usize = 28;
const MAX_SAMPLES: usize = 32 * 1024;
const RATE: u32 = 16000;

/// OL20 carries a 128-bit session token. The transport binds that token to a
/// local session on an authenticated connection, without truncating the token.
pub struct FrameCodec {
    source: RemoteSession,
    token: [u8; 16],
}

impl FrameCodec {
    pub fn new(source: RemoteSession, token: [u8; 16]) -> Self {
        Self { source, token }
    }

    pub fn encode(
        &self,
        sequence: SequenceNo,
        pcm: &NormalizedPcm,
    ) -> Result<Vec<u8>, RemoteError> {
        if !(1..=MAX_SAMPLES).contains(&pcm.0.len()) {
            return Err(RemoteError::InvalidFrame);
        }
        let mut packet = Vec::with_capacity(HEADER + 2 * pcm.0.len());
        packet.extend_from_slice(b"OL20");
        packet.extend_from_slice(&self.token);
        packet.extend_from_slice(&sequence.0.to_be_bytes());
        packet.extend(pcm.0.iter().flat_map(|sample| sample.to_le_bytes()));
        Ok(packet)
    }

    /// The protocol has no timestamp field. The receiver supplies its monotonic arrival time.
    pub fn decode(
        &self,
        packet: &[u8],
        timestamp: MonotonicTick,
    ) -> Result<RemoteInput, RemoteError> {
        if !(HEADER + 2..=HEADER + MAX_SAMPLES * 2).contains(&packet.len())
            || !packet.len().is_multiple_of(2)
            || &packet[..4] != b"OL20"
            || packet[4..20] != self.token
        {
            return Err(RemoteError::InvalidFrame);
        }
        let sequence = u64::from_be_bytes(packet[20..HEADER].try_into().unwrap());
        let samples = packet[HEADER..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|bytes| f32::from(i16::from_le_bytes(*bytes)) / 32768.0)
            .collect();
        Ok(RemoteInput::Audio {
            source: self.source,
            frame: AudioFrame {
                sequence: SequenceNo(sequence),
                timestamp,
                sample_rate: RATE.try_into().unwrap(),
                channels: 1.try_into().unwrap(),
                samples,
                discontinuity: false,
            },
        })
    }
}

pub(crate) fn validate(frame: &AudioFrame) -> Result<(), RemoteError> {
    if frame.sample_rate.get() != RATE
        || frame.channels.get() != 1
        || frame.discontinuity
        || !(1..=MAX_SAMPLES).contains(&frame.samples.len())
        || frame.samples.iter().any(|s| !(-1.0..=1.0).contains(s))
    {
        return Err(RemoteError::InvalidFrame);
    }
    Ok(())
}
