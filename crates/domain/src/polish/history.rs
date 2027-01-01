//! Distinguish repeated dictation from a model copying an unrelated previous turn.

use std::collections::HashSet;
use unicode_normalization::UnicodeNormalization;

use super::bounded_levenshtein;

const MIN_HISTORY_ECHO_CHARS: usize = 4;
const FULL_ECHO_MIN_SIMILARITY: f64 = 0.85;
const FULL_ECHO_MAX_INPUT_SIMILARITY: f64 = 0.50;
const FULL_ECHO_MIN_MARGIN: f64 = 0.35;
const FULL_ECHO_MAX_RAW_HISTORY_SIMILARITY: f64 = 0.70;
const FULL_ECHO_MAX_RAW_CONTAINMENT: f64 = 0.60;

const MIXED_ECHO_MIN_CHARS: usize = 8;
const MIXED_ECHO_MAX_RAW_CONTAINMENT: f64 = 0.50;

const MAX_NORMALIZED_CHARS: usize = 2_048;

/// Returns `true` when `output` appears to echo (or splice in) a prior history
/// item instead of polishing `raw_input`. Legitimate exact/near repeats and
/// heavy filler removal from `raw_input` are allowed through.
pub fn history_echo_detected(
    raw_input: &str,
    output: &str,
    history_candidates: &[(&str, &str)],
) -> bool {
    if history_candidates.is_empty() {
        return false;
    }
    let out = normalize_chars(output);
    let raw = normalize_chars(raw_input);
    if out.is_empty() || raw.is_empty() {
        return false;
    }

    let raw_bigrams = char_bigrams(&raw);
    let mut sim_out_raw_cache: Option<f64> = None;

    for &(prior_raw, prior_polished) in history_candidates {
        // A repeated utterance can legitimately produce the same translation,
        // even when the translation shares no characters with the input.
        let prior = normalize_chars(prior_raw);
        if !prior.is_empty()
            && (raw == prior
                || (prior.len() >= MIN_HISTORY_ECHO_CHARS
                    && (contains_slice(&raw, &prior)
                        || bigram_containment(&prior, &raw_bigrams)
                            >= FULL_ECHO_MAX_RAW_CONTAINMENT
                        || similarity_at_least(
                            &raw,
                            &prior,
                            FULL_ECHO_MAX_RAW_HISTORY_SIMILARITY,
                        )
                        .is_some())))
        {
            continue;
        }
        for history in [prior, normalize_chars(prior_polished)] {
            if history.len() < MIN_HISTORY_ECHO_CHARS {
                continue;
            }
            if is_full_echo(&raw, &out, &history, &raw_bigrams, &mut sim_out_raw_cache)
                || is_mixed_echo(&raw, &out, &history, &raw_bigrams)
            {
                return true;
            }
        }
    }
    false
}

fn is_full_echo(
    raw: &[char],
    out: &[char],
    history: &[char],
    raw_bigrams: &HashSet<(char, char)>,
    sim_out_raw_cache: &mut Option<f64>,
) -> bool {
    let Some(sim_out_history) = similarity_at_least(out, history, FULL_ECHO_MIN_SIMILARITY) else {
        return false;
    };
    if bigram_containment(history, raw_bigrams) >= FULL_ECHO_MAX_RAW_CONTAINMENT {
        return false;
    }
    if similarity_at_least(raw, history, FULL_ECHO_MAX_RAW_HISTORY_SIMILARITY).is_some() {
        return false;
    }
    let sim_out_raw = *sim_out_raw_cache.get_or_insert_with(|| similarity(out, raw));
    sim_out_raw < FULL_ECHO_MAX_INPUT_SIMILARITY
        && (sim_out_history - sim_out_raw) >= FULL_ECHO_MIN_MARGIN
}

fn is_mixed_echo(
    raw: &[char],
    out: &[char],
    history: &[char],
    raw_bigrams: &HashSet<(char, char)>,
) -> bool {
    history.len() >= MIXED_ECHO_MIN_CHARS
        && out.len() > history.len()
        && contains_slice(out, history)
        && !contains_slice(raw, history)
        && bigram_containment(history, raw_bigrams) < MIXED_ECHO_MAX_RAW_CONTAINMENT
}

fn normalize_chars(text: &str) -> Vec<char> {
    text.nfkc()
        .flat_map(char::to_lowercase)
        .filter(|ch| ch.is_alphanumeric())
        .take(MAX_NORMALIZED_CHARS)
        .collect()
}

fn contains_slice(haystack: &[char], needle: &[char]) -> bool {
    !needle.is_empty()
        && haystack.len() >= needle.len()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

fn char_bigrams(chars: &[char]) -> HashSet<(char, char)> {
    chars.windows(2).map(|pair| (pair[0], pair[1])).collect()
}

fn bigram_containment(needle: &[char], haystack_bigrams: &HashSet<(char, char)>) -> f64 {
    if needle.len() < 2 {
        return 0.0;
    }
    let total = needle.len() - 1;
    let hits = needle
        .windows(2)
        .filter(|pair| haystack_bigrams.contains(&(pair[0], pair[1])))
        .count();
    hits as f64 / total as f64
}

fn similarity_at_least(left: &[char], right: &[char], min_similarity: f64) -> Option<f64> {
    let max_len = left.len().max(right.len());
    if max_len == 0 {
        return Some(1.0);
    }
    let max_distance = ((1.0 - min_similarity) * max_len as f64).floor() as usize;
    let distance = bounded_levenshtein(left, right, max_distance)?;
    let score = 1.0 - distance as f64 / max_len as f64;
    (score >= min_similarity).then_some(score)
}

fn similarity(left: &[char], right: &[char]) -> f64 {
    let max_len = left.len().max(right.len());
    if max_len == 0 {
        return 1.0;
    }
    let upper_bound = left.len().min(right.len()) as f64 / max_len as f64;
    if upper_bound < FULL_ECHO_MAX_INPUT_SIMILARITY {
        return upper_bound;
    }
    let distance = bounded_levenshtein(left, right, max_len).unwrap_or(max_len);
    1.0 - distance as f64 / max_len as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_full_echo_of_prior_polished_or_raw_turn() {
        let candidates = [("去买一张明天飞上海的机票", "去买一张明天飞上海的机票。")];
        let current_raw =
            "今天直播间这款产品原价两百九十九现在只需要九十九块钱大家赶紧点击下方链接下单购买";
        assert!(history_echo_detected(
            current_raw,
            "去买一张明天飞上海的机票。",
            &candidates
        ));
        assert!(history_echo_detected(
            current_raw,
            "去买一张明天飞上海的机票",
            &candidates
        ));
    }

    #[test]
    fn detects_mixed_output_splicing_prior_turn() {
        let candidates = [("", "帮我买一张去上海的机票。")];
        assert!(history_echo_detected(
            "今天下午三点在会议室讨论版本发布",
            "帮我买一张去上海的机票。今天下午三点在会议室讨论版本发布。",
            &candidates
        ));
    }

    #[test]
    fn detects_unrelated_history_echo_for_short_filler_input() {
        let candidates = [("", "帮我订明天去北京的高铁票")];
        assert!(history_echo_detected(
            "嗯",
            "帮我订明天去北京的高铁票。",
            &candidates
        ));
    }

    #[test]
    fn allows_legitimate_exact_repeat_near_repeat_and_extension() {
        let candidates = [("", "帮我买一张去上海的机票。")];
        assert!(!history_echo_detected(
            "帮我买一张去上海的机票",
            "帮我买一张去上海的机票。",
            &candidates
        ));
        assert!(!history_echo_detected(
            "帮我买一张去上海的机票然后订酒店",
            "帮我买一张去上海的机票，然后订酒店。",
            &candidates
        ));
        assert!(!history_echo_detected(
            "帮我打开一下设置界面",
            "帮我打开设置界面。",
            &[("", "帮我打开设置界面。")]
        ));
    }

    #[test]
    fn allows_heavy_filler_removal_and_short_utterances() {
        assert!(!history_echo_detected(
            "嗯那个就是我觉得我明天要开会讨论一下那个项目方案吧",
            "我明天要开会讨论项目方案。",
            &[("", "我明天要开会讨论项目方案。")]
        ));
        assert!(!history_echo_detected("你好", "好的", &[("", "好的")]));
        assert!(!history_echo_detected(
            "",
            "帮我买机票",
            &[("", "帮我买机票")]
        ));
        assert!(!history_echo_detected("新内容", "", &[("", "帮我买机票")]));
        assert!(!history_echo_detected("新内容", "新内容。", &[]));
    }

    #[test]
    fn repeated_sources_keep_their_own_translation_but_not_another_turns() {
        let paired = [
            (
                "请帮我确认这个软件的开发进度和发布计划",
                "請幫我確認這個軟體的開發進度和發布計劃",
            ),
            ("明天早上七点", "Tomorrow at seven"),
        ];
        assert!(!history_echo_detected(paired[0].0, paired[0].1, &paired));
        assert!(!history_echo_detected(
            "请帮我确认这个软件的开发进度和发布计划，列成表格",
            paired[0].1,
            &paired
        ));
        assert!(history_echo_detected(paired[0].0, paired[1].1, &paired));
        assert!(history_echo_detected(
            "编译器报类型错误",
            paired[0].1,
            &paired
        ));
    }
}
