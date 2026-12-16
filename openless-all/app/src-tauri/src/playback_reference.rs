//! Playback-only capture, separate from the primary microphone backend.
use super::{CaptureDiagnostics, RecorderError};
use openless_core::ReferenceAudioBuffer;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Instant;

pub(super) fn capture_time(info: &cpal::InputCallbackInfo) -> Instant {
    let now = Instant::now();
    let timestamp = info.timestamp();
    match timestamp.callback.duration_since(&timestamp.capture) {
        Some(delay) => now.checked_sub(delay).unwrap_or(now),
        None => timestamp
            .capture
            .duration_since(&timestamp.callback)
            .and_then(|ahead| now.checked_add(ahead))
            .unwrap_or(now),
    }
}

pub(super) struct PlaybackReference;
pub(super) fn start(
    _stop: &Arc<AtomicBool>,
    _diagnostics: &Arc<CaptureDiagnostics>,
) -> Result<(PlaybackReference, Arc<ReferenceAudioBuffer>), RecorderError> {
    Err(RecorderError::EngineFailed(
        "playback reference is unavailable in this host; Linux uses the Linux recorder".into(),
    ))
}
