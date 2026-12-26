//! Canonical dictation PCM format constants.

/// Canonical dictation PCM sample rate: 16 kHz, 16-bit signed LE, mono.
pub const DICTATION_SAMPLE_RATE: u32 = 16_000;
/// Bytes per millisecond for canonical 16 kHz / 16-bit / mono PCM (32 B/ms).
pub const DICTATION_BYTES_PER_MS: u64 = DICTATION_SAMPLE_RATE as u64 * 2 / 1_000;
