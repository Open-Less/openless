//! Bounded recovery work for recordings longer than five minutes.

use super::{DICTATION_BYTES_PER_MS, DICTATION_SAMPLE_RATE};

pub const THRESHOLD_MS: u64 = 5 * 60 * 1_000;
pub const RECOVERY_CHUNK_BYTES: usize = DICTATION_SAMPLE_RATE as usize * 2 * 60;
/// Minimum tail length (1 second of 16 kHz / 16-bit / mono PCM). Shorter tails
/// are rebalanced with the preceding segment instead of opening a tiny ASR session.
pub const MIN_RECOVERY_TAIL_BYTES: usize = DICTATION_SAMPLE_RATE as usize * 2;
pub const POLISH_CHUNK_CHARS: usize = 4_000;

pub fn is_long(bytes: u64) -> bool {
    bytes > THRESHOLD_MS * DICTATION_BYTES_PER_MS
}

pub fn duration_ms(bytes: u64) -> u64 {
    bytes / DICTATION_BYTES_PER_MS
}

/// Lazy, constant-space iterator of contiguous, sample-aligned `(offset, len)`
/// segments for replaying or recovering PCM audio without emitting sub-second
/// tail fragments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplaySegments {
    offset: u64,
    full_chunks: u64,
    tail_first: Option<u64>,
    tail_second: Option<u64>,
}

impl ReplaySegments {
    fn empty() -> Self {
        Self {
            offset: 0,
            full_chunks: 0,
            tail_first: None,
            tail_second: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.full_chunks == 0 && self.tail_first.is_none() && self.tail_second.is_none()
    }

    pub fn has_multiple(&self) -> bool {
        self.segment_count_u64() > 1
    }

    fn segment_count_u64(&self) -> u64 {
        self.full_chunks
            .saturating_add(u64::from(self.tail_first.is_some()))
            .saturating_add(u64::from(self.tail_second.is_some()))
    }
}

impl Iterator for ReplaySegments {
    type Item = (u64, u64);

    fn next(&mut self) -> Option<Self::Item> {
        let len = if self.full_chunks > 0 {
            self.full_chunks -= 1;
            RECOVERY_CHUNK_BYTES as u64
        } else if let Some(len) = self.tail_first.take() {
            len
        } else {
            self.tail_second.take()?
        };
        let offset = self.offset;
        self.offset = self.offset.saturating_add(len);
        Some((offset, len))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        usize::try_from(self.segment_count_u64()).map_or((usize::MAX, None), |len| (len, Some(len)))
    }
}

impl std::iter::FusedIterator for ReplaySegments {}

/// Plans contiguous, sample-aligned `(offset, len)` segments for replaying or
/// recovering PCM audio without emitting sub-second tail fragments.
///
/// Recordings longer than `THRESHOLD_MS` always segment up to 60 seconds.
/// Volcengine `bigmodel_async` also segments buffered/archived replays longer
/// than 60 seconds so long batch pushes do not trip `45000081` timeouts.
/// When the trailing remainder is smaller than `MIN_RECOVERY_TAIL_BYTES`, the
/// last two segments are rebalanced into two halves so every segment stays
/// within `[1s, 60s]` and zero bytes are dropped.
pub fn replay_segments(provider_type: &str, total_bytes: u64) -> ReplaySegments {
    if total_bytes == 0 {
        return ReplaySegments::empty();
    }
    let max_chunk = RECOVERY_CHUNK_BYTES as u64;
    let should_segment =
        is_long(total_bytes) || chunks_initial_stable_replay(provider_type, total_bytes);
    if !should_segment {
        return ReplaySegments {
            offset: 0,
            full_chunks: 0,
            tail_first: Some(total_bytes),
            tail_second: None,
        };
    }
    let full_chunks = total_bytes / max_chunk;
    let remainder = total_bytes % max_chunk;
    if remainder > 0 && remainder < MIN_RECOVERY_TAIL_BYTES as u64 && full_chunks >= 1 {
        let pair = max_chunk + remainder;
        // Keep the split 2-byte sample-aligned without dropping an odd trailing byte.
        let first = (pair / 2).div_ceil(2) * 2;
        let second = pair - first;
        ReplaySegments {
            offset: 0,
            full_chunks: full_chunks - 1,
            tail_first: Some(first),
            tail_second: Some(second),
        }
    } else {
        ReplaySegments {
            offset: 0,
            full_chunks,
            tail_first: (remainder > 0).then_some(remainder),
            tail_second: None,
        }
    }
}

/// Whether an initial stable-mode (record-then-upload) request should segment
/// before calling the provider, rather than sending one stream and segmenting only on recovery.
pub fn chunks_initial_stable_replay(provider_type: &str, total_bytes: u64) -> bool {
    provider_type == "volcengine" && total_bytes > RECOVERY_CHUNK_BYTES as u64
}

/// Split long text into bounded chunks along sentence or paragraph boundaries.
pub fn text_chunks(text: &str) -> Vec<&str> {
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
        let per_second = u64::from(DICTATION_SAMPLE_RATE) * 2;
        assert_eq!(duration_ms(300 * per_second), THRESHOLD_MS);
        assert!(duration_ms(300 * per_second + 32) > THRESHOLD_MS);
        assert_eq!(duration_ms(31 * 60 * per_second), 31 * 60 * 1_000);
    }

    #[test]
    fn replay_segments_rebalance_subsecond_tails_without_dropping_bytes() {
        let per_second = u64::from(DICTATION_SAMPLE_RATE) * 2;
        let max_chunk = RECOVERY_CHUNK_BYTES as u64;
        let min_tail = MIN_RECOVERY_TAIL_BYTES as u64;

        assert!(replay_segments("volcengine", 0).is_empty());
        assert_eq!(replay_segments("volcengine", 0).size_hint(), (0, Some(0)));
        assert!(!replay_segments("volcengine", 0).has_multiple());
        assert_eq!(
            replay_segments("fixture-asr", 300 * per_second).collect::<Vec<_>>(),
            vec![(0, 300 * per_second)]
        );
        assert_eq!(
            replay_segments("whisper", 126 * per_second).collect::<Vec<_>>(),
            vec![(0, 126 * per_second)]
        );
        assert_eq!(
            replay_segments("volcengine", 60 * per_second).collect::<Vec<_>>(),
            vec![(0, 60 * per_second)]
        );
        assert!(!replay_segments("volcengine", 60 * per_second).has_multiple());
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
            replay_segments("volcengine", max_chunk + 2).collect::<Vec<_>>(),
            vec![(0, 960_002), (960_002, 960_000)]
        );
        // Exact 1s tail keeps standard 60s prefix + 1s tail.
        assert_eq!(
            replay_segments("volcengine", max_chunk + min_tail).collect::<Vec<_>>(),
            vec![(0, max_chunk), (max_chunk, min_tail)]
        );
        // 120s + 2 bytes keeps first 60s and rebalances the last two.
        assert_eq!(
            replay_segments("volcengine", 2 * max_chunk + 2).collect::<Vec<_>>(),
            vec![
                (0, max_chunk),
                (max_chunk, 960_002),
                (max_chunk + 960_002, 960_000)
            ]
        );
        // 300s + 3,200 bytes (100ms) rebalances the last two segments to 30.05s each.
        assert_eq!(
            replay_segments("fixture-asr", 5 * max_chunk + 3_200).collect::<Vec<_>>(),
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
            replay_segments("fixture-asr", 301 * per_second).collect::<Vec<_>>(),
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
            ("volcengine", 1),
            ("volcengine", max_chunk),
            ("volcengine", max_chunk + 1),
            ("volcengine", max_chunk + 2),
            ("volcengine", max_chunk + min_tail - 1),
            ("volcengine", max_chunk + 3_200),
            ("volcengine", max_chunk + min_tail - 2),
            ("volcengine", max_chunk + min_tail),
            ("volcengine", 2 * max_chunk),
            ("volcengine", 126 * per_second + 16_000),
            ("fixture-asr", 5 * max_chunk),
            ("fixture-asr", 5 * max_chunk + 1),
            ("fixture-asr", 5 * max_chunk + 2),
            ("fixture-asr", 5 * max_chunk + min_tail - 1),
            ("fixture-asr", 301 * per_second),
            ("fixture-asr", 6 * max_chunk),
            ("fixture-asr", 1_861 * per_second),
        ] {
            let mut iter = replay_segments(provider, total);
            let mut remaining = iter.segment_count_u64();
            let mut segments = Vec::new();
            while let Some(seg) = iter.next() {
                remaining -= 1;
                assert_eq!(
                    iter.size_hint(),
                    (remaining as usize, Some(remaining as usize)),
                    "{provider} total={total}"
                );
                segments.push(seg);
            }
            assert_eq!(iter.next(), None, "{provider} total={total}");
            assert!(iter.is_empty(), "{provider} total={total}");
            assert_eq!(iter.size_hint(), (0, Some(0)), "{provider} total={total}");
            let should_segment = is_long(total) || chunks_initial_stable_replay(provider, total);
            let mut cursor = 0u64;
            for &(offset, len) in &segments {
                assert_eq!(offset, cursor, "{provider} total={total}");
                assert!(
                    offset.is_multiple_of(2),
                    "{provider} total={total} offset={offset}"
                );
                if should_segment {
                    assert!(len <= max_chunk, "{provider} total={total} len={len}");
                } else {
                    assert_eq!(len, total, "{provider} total={total} len={len}");
                }
                if total >= min_tail {
                    assert!(len >= min_tail, "{provider} total={total} len={len}");
                }
                cursor += len;
            }
            assert_eq!(cursor, total, "{provider} total={total}");
        }
    }

    #[test]
    fn replay_segments_handles_extreme_u64_metadata_lazily_and_without_overflow() {
        // A Copy iterator with bounded stack size cannot heap-allocate for untrusted lengths.
        fn assert_copy<T: Copy>() {}
        assert_copy::<ReplaySegments>();
        assert!(std::mem::size_of::<ReplaySegments>() <= 64);

        let max_chunk = RECOVERY_CHUNK_BYTES as u64;
        let min_tail = MIN_RECOVERY_TAIL_BYTES as u64;
        let base_full = u64::MAX / max_chunk;
        let aligned_base = base_full * max_chunk;
        let cases = [
            u64::MAX,
            u64::MAX - 1,
            aligned_base,
            aligned_base + 1,
            aligned_base + 2,
            aligned_base + min_tail - 1,
            aligned_base + min_tail,
        ];

        for provider in ["volcengine", "whisper"] {
            for total in cases {
                let segments = replay_segments(provider, total);
                let expected_full = total / max_chunk;
                let remainder = total % max_chunk;
                let expected_count = expected_full + u64::from(remainder > 0);
                // Every case exceeds 32-bit usize so size_hint must clamp to (usize::MAX, None) on 32-bit targets.
                assert!(
                    u32::try_from(expected_count).is_err(),
                    "{provider} total={total}"
                );
                assert!(!segments.is_empty(), "{provider} total={total}");
                assert!(segments.has_multiple(), "{provider} total={total}");
                let expected_hint = usize::try_from(expected_count)
                    .map_or((usize::MAX, None), |len| (len, Some(len)));
                assert_eq!(
                    segments.size_hint(),
                    expected_hint,
                    "{provider} total={total}"
                );
                assert_eq!(
                    segments.take(3).size_hint(),
                    (3, Some(3)),
                    "{provider} total={total}"
                );

                // Taking only the prefix executes in O(1) without materializing the full plan.
                let prefix = segments.take(3).collect::<Vec<_>>();
                assert_eq!(
                    prefix,
                    vec![
                        (0, max_chunk),
                        (max_chunk, max_chunk),
                        (2 * max_chunk, max_chunk)
                    ],
                    "{provider} total={total}"
                );

                // Reconstruct total length and verify tail alignment directly without iterating trillions of chunks.
                let tail_sum = segments
                    .tail_first
                    .unwrap_or(0)
                    .checked_add(segments.tail_second.unwrap_or(0))
                    .expect("tail lengths must not overflow");
                let leading_bytes = segments
                    .full_chunks
                    .checked_mul(max_chunk)
                    .expect("leading full chunk bytes must not overflow");
                assert_eq!(
                    leading_bytes.checked_add(tail_sum),
                    Some(total),
                    "{provider} total={total}"
                );
                if remainder > 0 && remainder < min_tail {
                    let first = segments.tail_first.expect("rebalanced first tail");
                    let second = segments.tail_second.expect("rebalanced second tail");
                    assert!(first.is_multiple_of(2), "{provider} total={total}");
                    assert!((min_tail..=max_chunk).contains(&first));
                    assert!((min_tail..=max_chunk).contains(&second));
                }

                // Step through the final segments starting right before the tail to verify zero offset overflow and fusion.
                let skip_chunks = segments.full_chunks - 1;
                let mut near_end = ReplaySegments {
                    offset: skip_chunks * max_chunk,
                    full_chunks: 1,
                    tail_first: segments.tail_first,
                    tail_second: segments.tail_second,
                };
                let mut cursor = near_end.offset;
                let mut emitted = 0usize;
                for (offset, len) in &mut near_end {
                    assert_eq!(offset, cursor, "{provider} total={total}");
                    assert!(offset.is_multiple_of(2), "{provider} total={total}");
                    assert!((min_tail..=max_chunk).contains(&len));
                    cursor = cursor
                        .checked_add(len)
                        .expect("offset must not overflow u64");
                    emitted += 1;
                }
                assert_eq!(cursor, total, "{provider} total={total}");
                assert!(emitted >= 1, "{provider} total={total}");
                assert_eq!(near_end.next(), None);
                assert_eq!(near_end.size_hint(), (0, Some(0)));
                assert!(near_end.is_empty());
            }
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
