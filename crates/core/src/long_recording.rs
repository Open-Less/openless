//! Bounded recovery work for recordings longer than five minutes.

pub(crate) const THRESHOLD_MS: u64 = 5 * 60 * 1_000;
pub(crate) const RECOVERY_CHUNK_BYTES: usize = crate::DICTATION_SAMPLE_RATE as usize * 2 * 60;
/// Minimum tail length (1 second of 16 kHz / 16-bit / mono PCM). Shorter tails
/// are rebalanced with the preceding segment instead of opening a tiny ASR session.
pub(crate) const MIN_RECOVERY_TAIL_BYTES: usize = crate::DICTATION_SAMPLE_RATE as usize * 2;
pub(crate) const POLISH_CHUNK_CHARS: usize = 4_000;

pub(crate) fn is_long(bytes: u64) -> bool {
    bytes > THRESHOLD_MS * u64::from(crate::DICTATION_SAMPLE_RATE) * 2 / 1_000
}

pub(crate) fn duration_ms(bytes: u64) -> u64 {
    bytes.saturating_mul(1_000) / (u64::from(crate::DICTATION_SAMPLE_RATE) * 2)
}

/// Plans contiguous, sample-aligned `(offset, len)` segments for replaying or
/// recovering PCM audio without emitting sub-second tail fragments.
///
/// Recordings longer than `THRESHOLD_MS` always segment up to 60 seconds.
/// Volcengine `bigmodel_async` also segments buffered/archived replays longer
/// than 60 seconds so long batch pushes do not trip `45000081` timeouts.
/// When the trailing remainder is smaller than `MIN_RECOVERY_TAIL_BYTES`, the
/// last two segments are rebalanced into two halves so every segment stays
/// within `[1s, 60s]` and zero bytes are dropped.
pub(crate) fn replay_segments(provider_type: &str, total_bytes: u64) -> Vec<(u64, u64)> {
    if total_bytes == 0 {
        return Vec::new();
    }
    let max_chunk = RECOVERY_CHUNK_BYTES as u64;
    let should_segment =
        is_long(total_bytes) || chunks_initial_stable_replay(provider_type, total_bytes);
    if !should_segment {
        return vec![(0, total_bytes)];
    }
    let full_chunks = total_bytes / max_chunk;
    let remainder = total_bytes % max_chunk;
    let mut segments =
        Vec::with_capacity(usize::try_from(full_chunks + u64::from(remainder > 0)).unwrap_or(0));
    let mut offset = 0u64;
    if remainder > 0 && remainder < MIN_RECOVERY_TAIL_BYTES as u64 && full_chunks >= 1 {
        for _ in 0..(full_chunks - 1) {
            segments.push((offset, max_chunk));
            offset += max_chunk;
        }
        let pair = max_chunk + remainder;
        // Keep the split 2-byte sample-aligned without dropping an odd trailing byte.
        let first = (pair / 2).div_ceil(2) * 2;
        let second = pair - first;
        segments.push((offset, first));
        offset += first;
        segments.push((offset, second));
    } else {
        for _ in 0..full_chunks {
            segments.push((offset, max_chunk));
            offset += max_chunk;
        }
        if remainder > 0 {
            segments.push((offset, remainder));
        }
    }
    segments
}

/// Whether an initial stable-mode (record-then-upload) request should segment
/// before calling the provider, rather than sending one stream and segmenting only on recovery.
pub(crate) fn chunks_initial_stable_replay(provider_type: &str, total_bytes: u64) -> bool {
    provider_type == "volcengine" && total_bytes > RECOVERY_CHUNK_BYTES as u64
}

/// Split long text into bounded chunks along sentence or paragraph boundaries.
pub(crate) fn text_chunks(text: &str) -> Vec<&str> {
    let mut chunks = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let mut boundary = None;
        let mut end = rest.len();
        for (index, (offset, character)) in rest.char_indices().enumerate() {
            if index == POLISH_CHUNK_CHARS {
                end = boundary.unwrap_or(offset);
                break;
            }
            if index >= POLISH_CHUNK_CHARS / 2
                && matches!(character, '\n' | '。' | '！' | '？' | '.' | '!' | '?')
            {
                boundary = Some(offset + character.len_utf8());
            }
        }
        chunks.push(&rest[..end]);
        rest = &rest[end..];
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exactly_five_minutes_is_normal_and_half_hour_exceeds_the_threshold() {
        let per_second = u64::from(crate::DICTATION_SAMPLE_RATE) * 2;
        assert_eq!(duration_ms(300 * per_second), THRESHOLD_MS);
        assert!(duration_ms(300 * per_second + 32) > THRESHOLD_MS);
        assert_eq!(duration_ms(31 * 60 * per_second), 31 * 60 * 1_000);
    }

    #[test]
    fn replay_segments_rebalance_subsecond_tails_without_dropping_bytes() {
        let per_second = u64::from(crate::DICTATION_SAMPLE_RATE) * 2;
        let max_chunk = RECOVERY_CHUNK_BYTES as u64;
        let min_tail = MIN_RECOVERY_TAIL_BYTES as u64;

        assert!(replay_segments("volcengine", 0).is_empty());
        assert_eq!(
            replay_segments("fixture-asr", 300 * per_second),
            vec![(0, 300 * per_second)]
        );
        assert_eq!(
            replay_segments("whisper", 126 * per_second),
            vec![(0, 126 * per_second)]
        );
        assert_eq!(
            replay_segments("volcengine", 60 * per_second),
            vec![(0, 60 * per_second)]
        );
        assert!(!chunks_initial_stable_replay(
            "fixture-asr",
            301 * per_second
        ));
        assert!(!chunks_initial_stable_replay("whisper", 301 * per_second));
        assert!(!chunks_initial_stable_replay("volcengine", 60 * per_second));
        assert!(chunks_initial_stable_replay(
            "volcengine",
            60 * per_second + 2
        ));

        // 60s + 2 bytes must rebalance into two ~30s sample-aligned segments, never a 2-byte tail.
        assert_eq!(
            replay_segments("volcengine", max_chunk + 2),
            vec![(0, 960_002), (960_002, 960_000)]
        );
        // Exact 1s tail keeps standard 60s prefix + 1s tail.
        assert_eq!(
            replay_segments("volcengine", max_chunk + min_tail),
            vec![(0, max_chunk), (max_chunk, min_tail)]
        );
        // 120s + 2 bytes keeps first 60s and rebalances the last two.
        assert_eq!(
            replay_segments("volcengine", 2 * max_chunk + 2),
            vec![
                (0, max_chunk),
                (max_chunk, 960_002),
                (max_chunk + 960_002, 960_000)
            ]
        );
        // 300s + 3,200 bytes (100ms) rebalances the last two segments to 30.05s each.
        assert_eq!(
            replay_segments("fixture-asr", 5 * max_chunk + 3_200),
            vec![
                (0, max_chunk),
                (max_chunk, max_chunk),
                (2 * max_chunk, max_chunk),
                (3 * max_chunk, max_chunk),
                (4 * max_chunk, 961_600),
                (4 * max_chunk + 961_600, 961_600),
            ]
        );
        // 301s keeps 5x60s + 1s tail.
        assert_eq!(
            replay_segments("fixture-asr", 301 * per_second),
            vec![
                (0, max_chunk),
                (max_chunk, max_chunk),
                (2 * max_chunk, max_chunk),
                (3 * max_chunk, max_chunk),
                (4 * max_chunk, max_chunk),
                (5 * max_chunk, per_second),
            ]
        );

        // Invariant check across boundary sizes, including odd byte length.
        for (provider, total) in [
            ("volcengine", max_chunk + 1),
            ("volcengine", max_chunk + 2),
            ("volcengine", max_chunk + 3_200),
            ("volcengine", max_chunk + min_tail - 2),
            ("volcengine", max_chunk + min_tail),
            ("volcengine", 126 * per_second + 16_000),
            ("fixture-asr", 5 * max_chunk + 2),
            ("fixture-asr", 301 * per_second),
            ("fixture-asr", 1_861 * per_second),
        ] {
            let segments = replay_segments(provider, total);
            let mut cursor = 0u64;
            for &(offset, len) in &segments {
                assert_eq!(offset, cursor, "{provider} total={total}");
                assert!(
                    offset.is_multiple_of(2),
                    "{provider} total={total} offset={offset}"
                );
                assert!(len <= max_chunk, "{provider} total={total} len={len}");
                assert!(len >= min_tail, "{provider} total={total} len={len}");
                cursor += len;
            }
            assert_eq!(cursor, total, "{provider} total={total}");
        }
    }

    #[test]
    fn unicode_and_boundary_whitespace_reassemble_without_a_missing_tail() {
        for text in [
            format!(
                "{}。\n  {}尾部唯一内容",
                "中文😀".repeat(4_000),
                "detail ".repeat(3_000)
            ),
            "x".repeat(20_001),
        ] {
            let chunks = text_chunks(&text);
            assert_eq!(chunks.concat(), text);
            assert!(chunks
                .iter()
                .all(|chunk| chunk.chars().count() <= POLISH_CHUNK_CHARS));
        }
    }
}
