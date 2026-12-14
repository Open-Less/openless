//! Thread budget for local (sherpa-onnx) offline decode.
//!
//! Offline decode is the dictation latency floor: the user waits for it after
//! releasing the hotkey. It therefore must not run single-threaded. Measurements
//! on a 12-core Windows box with `sense-voice-small-zh` int8 and a 15.0 s
//! utterance (7 reps, median wall time) showed:
//! - 1 thread: 2.265s (1.00x)
//! - 2 threads: 1.378s (1.64x)
//! - 3 threads: 1.026s (2.21x)
//! - 4 threads: 1.019s (2.22x)
//! - 6 threads: 1.275s (1.78x)
//!
//! Three is the knee; past four the ONNX worker pool oversubscribes and loses
//! time. Output is unchanged across thread counts, so raising the thread count
//! is a pure latency win.
//!
//! Scope: these numbers are for SenseVoice only. Whisper and Paraformer keep
//! their existing single-thread choice.
//!
//! Safety: sherpa-onnx recognizers are not reentrant. The host drives every
//! decode through a serialized gate (`run_serialized_decode`), so a larger
//! intra-op pool never means two concurrent decodes on one recognizer.

/// Upper bound on ONNX intra-op threads for SenseVoice offline decode.
pub const SENSE_VOICE_DECODE_MAX_THREADS: usize = 3;

/// ONNX intra-op threads to request for SenseVoice offline decode on a host
/// with `cores` logical CPUs.
///
/// Clamped to `[1, SENSE_VOICE_DECODE_MAX_THREADS]`: a single-core host still
/// gets a valid pool, and a many-core host avoids oversubscription.
pub fn sense_voice_decode_threads_for(cores: usize) -> i32 {
    cores.clamp(1, SENSE_VOICE_DECODE_MAX_THREADS) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_core_host_still_gets_a_valid_pool() {
        assert_eq!(sense_voice_decode_threads_for(0), 1);
        assert_eq!(sense_voice_decode_threads_for(1), 1);
    }

    #[test]
    fn pool_grows_with_cores_up_to_the_knee() {
        assert_eq!(sense_voice_decode_threads_for(2), 2);
        assert_eq!(sense_voice_decode_threads_for(3), 3);
    }

    #[test]
    fn many_core_host_does_not_oversubscribe() {
        assert_eq!(sense_voice_decode_threads_for(4), 3);
        assert_eq!(sense_voice_decode_threads_for(12), 3);
        assert_eq!(sense_voice_decode_threads_for(usize::MAX), 3);
    }

    #[test]
    fn windows_is_not_pinned_to_a_single_worker() {
        assert!(
            sense_voice_decode_threads_for(12) > 1,
            "SenseVoice offline decode must use more than one ONNX worker on a multi-core host"
        );
    }
}
