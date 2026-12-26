//! Bounded Levenshtein edit distance over Unicode scalar slices.

/// Computes the exact Levenshtein distance between `left` and `right` when it
/// is at most `max_distance`, returning `None` otherwise.
///
/// Uses length-difference rejection, common prefix/suffix trimming, and a
/// tight banded rolling DP so small thresholds stay bounded in memory and work.
pub fn bounded_levenshtein(left: &[char], right: &[char], max_distance: usize) -> Option<usize> {
    if max_distance == 0 {
        return (left == right).then_some(0);
    }
    if left.len().abs_diff(right.len()) > max_distance {
        return None;
    }

    let prefix = left
        .iter()
        .zip(right.iter())
        .take_while(|(a, b)| a == b)
        .count();
    let mut left = &left[prefix..];
    let mut right = &right[prefix..];

    let suffix = left
        .iter()
        .rev()
        .zip(right.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    left = &left[..left.len() - suffix];
    right = &right[..right.len() - suffix];

    if left.len() < right.len() {
        std::mem::swap(&mut left, &mut right);
    }

    let n = left.len();
    let m = right.len();
    if m == 0 {
        return (n <= max_distance).then_some(n);
    }

    // Distance never exceeds `n`, so clamping prevents `limit + 1` overflow for `usize::MAX`.
    let limit = max_distance.min(n);
    let diff = n - m;
    let half_slack = (limit - diff) / 2;
    let lower_offset = half_slack + diff;
    let upper_offset = half_slack;

    if lower_offset + upper_offset < m {
        banded_diagonal_distance(left, right, limit, lower_offset, upper_offset)
    } else {
        banded_column_distance(left, right, limit, lower_offset, upper_offset)
    }
}

/// Diagonal-indexed banded DP using `O(limit)` memory when the band is narrower than `right`.
fn banded_diagonal_distance(
    left: &[char],
    right: &[char],
    limit: usize,
    lower_offset: usize,
    upper_offset: usize,
) -> Option<usize> {
    let n = left.len();
    let m = right.len();
    let width = lower_offset + upper_offset + 1;
    let sentinel = limit + 1;
    let mut prev = vec![sentinel; width];
    let mut curr = vec![sentinel; width];

    for j in 0..=upper_offset {
        prev[j + lower_offset] = j;
    }

    for (row, &left_ch) in left.iter().enumerate() {
        let i = row + 1;
        let j_min = i.saturating_sub(lower_offset);
        let j_max = i.saturating_add(upper_offset).min(m);
        let idx_min = j_min + lower_offset - i;
        let idx_max = j_max + lower_offset - i;
        let mut row_min = sentinel;

        for (offset, j) in (j_min..=j_max).enumerate() {
            let idx = idx_min + offset;
            let value = if j == 0 {
                i
            } else {
                let diag = prev[idx] + usize::from(left_ch != right[j - 1]);
                let delete = if idx + 1 < width {
                    prev[idx + 1] + 1
                } else {
                    sentinel
                };
                let insert = if idx > idx_min {
                    curr[idx - 1] + 1
                } else {
                    sentinel
                };
                diag.min(delete).min(insert)
            };
            curr[idx] = value;
            row_min = row_min.min(value);
        }

        if row_min > limit {
            return None;
        }
        std::mem::swap(&mut prev, &mut curr);
        debug_assert!(idx_max < width);
    }

    let final_idx = m + lower_offset - n;
    let distance = prev[final_idx];
    (distance <= limit).then_some(distance)
}

/// Column-indexed banded DP using `O(right.len())` memory when the band spans `right`.
fn banded_column_distance(
    left: &[char],
    right: &[char],
    limit: usize,
    lower_offset: usize,
    upper_offset: usize,
) -> Option<usize> {
    let m = right.len();
    let sentinel = limit + 1;
    let mut prev = vec![sentinel; m + 1];
    let mut curr = vec![sentinel; m + 1];
    let mut prev_j_max = upper_offset.min(m);

    for (j, slot) in prev.iter_mut().enumerate().take(prev_j_max + 1) {
        *slot = j;
    }

    for (row, &left_ch) in left.iter().enumerate() {
        let i = row + 1;
        let j_min = i.saturating_sub(lower_offset);
        let j_max = i.saturating_add(upper_offset).min(m);
        let mut row_min = sentinel;

        for j in j_min..=j_max {
            let value = if j == 0 {
                i
            } else {
                let diag = prev[j - 1] + usize::from(left_ch != right[j - 1]);
                let delete = if j <= prev_j_max {
                    prev[j] + 1
                } else {
                    sentinel
                };
                let insert = if j > j_min { curr[j - 1] + 1 } else { sentinel };
                diag.min(delete).min(insert)
            };
            curr[j] = value;
            row_min = row_min.min(value);
        }

        if row_min > limit {
            return None;
        }
        std::mem::swap(&mut prev, &mut curr);
        prev_j_max = j_max;
    }

    let distance = prev[m];
    (distance <= limit).then_some(distance)
}

#[cfg(test)]
mod tests {
    use super::bounded_levenshtein;

    fn reference_levenshtein(left: &[char], right: &[char]) -> usize {
        let mut dp = vec![vec![0usize; right.len() + 1]; left.len() + 1];
        for (i, row) in dp.iter_mut().enumerate() {
            row[0] = i;
        }
        for (j, cell) in dp[0].iter_mut().enumerate() {
            *cell = j;
        }
        for (i, &left_ch) in left.iter().enumerate() {
            for (j, &right_ch) in right.iter().enumerate() {
                let sub = dp[i][j] + usize::from(left_ch != right_ch);
                let del = dp[i][j + 1] + 1;
                let ins = dp[i + 1][j] + 1;
                dp[i + 1][j + 1] = sub.min(del).min(ins);
            }
        }
        dp[left.len()][right.len()]
    }

    fn chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    fn assert_matches_reference(left: &[char], right: &[char], max_distance: usize) {
        let exact = reference_levenshtein(left, right);
        let expected = (exact <= max_distance).then_some(exact);
        assert_eq!(
            bounded_levenshtein(left, right, max_distance),
            expected,
            "left={left:?} right={right:?} max_distance={max_distance}"
        );
        assert_eq!(
            bounded_levenshtein(right, left, max_distance),
            expected,
            "swapped left={right:?} right={left:?} max_distance={max_distance}"
        );
    }

    #[test]
    fn handles_empty_zero_and_usize_max_thresholds() {
        assert_eq!(bounded_levenshtein(&[], &[], 0), Some(0));
        assert_eq!(bounded_levenshtein(&[], &[], usize::MAX), Some(0));
        assert_eq!(bounded_levenshtein(&[], &chars("abc"), 0), None);
        assert_eq!(bounded_levenshtein(&[], &chars("abc"), 2), None);
        assert_eq!(bounded_levenshtein(&[], &chars("abc"), 3), Some(3));
        assert_eq!(
            bounded_levenshtein(&chars("你好"), &[], usize::MAX),
            Some(2)
        );
        assert_eq!(
            bounded_levenshtein(&chars("你好"), &chars("你好"), 0),
            Some(0)
        );
        assert_eq!(bounded_levenshtein(&chars("你好"), &chars("你坏"), 0), None);
        assert_eq!(
            bounded_levenshtein(&chars("你好"), &chars("你坏"), 1),
            Some(1)
        );
        assert_eq!(
            bounded_levenshtein(&chars("kitten"), &chars("sitting"), usize::MAX),
            Some(3)
        );
    }

    #[test]
    fn handles_unicode_scalars_and_combining_marks() {
        let cjk_a = chars("你好世界");
        let cjk_b = chars("你坏世杰");
        assert_matches_reference(&cjk_a, &cjk_b, 1);
        assert_matches_reference(&cjk_a, &cjk_b, 2);
        assert_matches_reference(&cjk_a, &cjk_b, usize::MAX);

        let decomposed = chars("cafe\u{0301}");
        let composed = chars("café");
        assert_matches_reference(&decomposed, &composed, 0);
        assert_matches_reference(&decomposed, &composed, 1);
        assert_matches_reference(&decomposed, &composed, 2);
        assert_matches_reference(&decomposed, &composed, usize::MAX);

        let emoji_a = chars("🚀🎉✨");
        let emoji_b = chars("🚀🔥✨!");
        assert_matches_reference(&emoji_a, &emoji_b, 1);
        assert_matches_reference(&emoji_a, &emoji_b, 2);
        assert_matches_reference(&emoji_a, &emoji_b, usize::MAX);
    }

    #[test]
    fn handles_overlapping_prefix_and_suffix_cases() {
        for (a, b) in [
            ("aaa", "aa"),
            ("aba", "ababa"),
            ("abc", "a"),
            ("ab", "ab"),
            ("ab", "ba"),
            ("abcd", "bcda"),
            ("axz", "ayw"),
            ("0123456789", "1234567890"),
            ("x012345678", "012345678y"),
        ] {
            let left = chars(a);
            let right = chars(b);
            for k in 0..=left.len().max(right.len()) + 1 {
                assert_matches_reference(&left, &right, k);
            }
            assert_matches_reference(&left, &right, usize::MAX);
        }
    }

    #[test]
    fn exhaustively_matches_reference_on_short_binary_unicode_strings() {
        let alphabet = ['a', '中'];
        let mut strings = vec![Vec::new()];
        let mut layer_start = 0;
        for _len in 1..=5 {
            let layer_end = strings.len();
            for i in layer_start..layer_end {
                for &ch in &alphabet {
                    let mut next = strings[i].clone();
                    next.push(ch);
                    strings.push(next);
                }
            }
            layer_start = layer_end;
        }

        for left in &strings {
            for right in &strings {
                for max_distance in [0, 1, 2, 3, 4, 5, usize::MAX] {
                    assert_matches_reference(left, right, max_distance);
                }
            }
        }
    }

    #[test]
    fn pseudo_random_pairs_match_reference_across_all_thresholds() {
        let alphabet = ['a', 'b', 'c', 'd', '中', '文', '🙂', '\u{0301}'];
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next_usize = |bound: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state as usize) % bound
        };

        for _ in 0..400 {
            let left_len = next_usize(25);
            let right_len = next_usize(25);
            let left: Vec<char> = (0..left_len)
                .map(|_| alphabet[next_usize(alphabet.len())])
                .collect();
            let right: Vec<char> = (0..right_len)
                .map(|_| alphabet[next_usize(alphabet.len())])
                .collect();
            let exact = reference_levenshtein(&left, &right);
            for k in 0..=left_len.max(right_len) + 1 {
                assert_eq!(
                    bounded_levenshtein(&left, &right, k),
                    (exact <= k).then_some(exact)
                );
            }
            assert_eq!(bounded_levenshtein(&left, &right, usize::MAX), Some(exact));
        }
    }

    #[test]
    fn long_strings_with_small_threshold_cover_diagonal_band() {
        let base: Vec<char> = (0..2_000).map(|i| ['a', 'b', 'c', 'd'][i % 4]).collect();
        let mut left = base.clone();
        let mut right = base;
        // Shift interior by inserting at start and deleting at end (distance = 2).
        left.insert(0, 'x');
        left.pop();
        assert_eq!(bounded_levenshtein(&left, &right, 1), None);
        assert_eq!(bounded_levenshtein(&left, &right, 2), Some(2));
        assert_eq!(bounded_levenshtein(&left, &right, 3), Some(2));

        // Add one more mismatch in the middle (distance = 3).
        right[1_000] = 'z';
        assert_eq!(bounded_levenshtein(&left, &right, 2), None);
        assert_eq!(bounded_levenshtein(&left, &right, 3), Some(3));
    }
}
