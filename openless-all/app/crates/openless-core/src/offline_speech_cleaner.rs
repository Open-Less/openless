//! Conservative, local-only speech cleanup. No ITN, guessed words or network calls.
//! Ambiguous repetitions (人人/看看) are retained; only stutter runs of >=3
//! whitelisted function words are compressed. This is not semantic correction.
use crate::types::CorrectionRule;

/// Optional ~15 MB ct-transformer INT8 adapter. None means absent/unavailable.
/// Implementations must not block on network or change the lexical content.
pub trait PunctuationRestorer: Send + Sync {
    fn restore(&self, text: &str) -> Option<String>;
}

#[derive(Default)]
pub struct OfflineSpeechCleaner<'a> {
    pub punctuation: Option<&'a dyn PunctuationRestorer>,
}

fn han(c: char) -> bool {
    ('\u{3400}'..='\u{9fff}').contains(&c)
}
fn separator(c: char) -> bool {
    c.is_whitespace() || matches!(c, ',' | '，' | '、')
}

impl OfflineSpeechCleaner<'_> {
    pub fn clean(&self, raw: &str, rules: &[CorrectionRule]) -> String {
        // Only isolated filler segments. Never remove prefixes in 那个地方/嗯好.
        let mut lexical = String::with_capacity(raw.len());
        let mut segment = String::new();
        for c in raw.chars().chain(std::iter::once('\0')) {
            if separator(c) || c == '\0' {
                if !matches!(
                    segment.as_str(),
                    "嗯" | "啊" | "呃" | "那个" | "就是说" | "然后呢"
                ) {
                    lexical.push_str(&segment);
                    if c != '\0' {
                        lexical.push(c);
                    }
                }
                segment.clear();
            } else {
                segment.push(c);
            }
        }
        let chars: Vec<char> = lexical.chars().collect();
        let mut compressed = String::with_capacity(lexical.len());
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            let mut end = i + 1;
            while end < chars.len() && chars[end] == c {
                end += 1;
            }
            let count = if end - i >= 3 && matches!(c, '我' | '你' | '他' | '她' | '这' | '那')
            {
                1
            } else {
                end - i
            };
            for _ in 0..count {
                compressed.push(c);
            }
            i = end;
        }
        // Existing user terminology/case correction remains the authority.
        let corrected = crate::correction::apply_correction_rules(&compressed, rules);
        let chars: Vec<char> = corrected.trim().chars().collect();
        let mut text = String::with_capacity(corrected.len());
        let mut pending_space = false;
        for (i, &c) in chars.iter().enumerate() {
            if c.is_whitespace() {
                pending_space = true;
                continue;
            }
            let previous = text.chars().next_back();
            let next = chars.get(i + 1).copied();
            let chinese_context = previous.is_some_and(han) || next.is_some_and(han);
            let c = if chinese_context {
                match c {
                    ',' => '，',
                    '!' => '！',
                    '?' => '？',
                    ';' => '；',
                    ':' => '：',
                    '.' if next.is_none() => '。',
                    _ => c,
                }
            } else {
                c
            };
            if let Some(prev) = previous {
                let mixed = (han(prev) && c.is_ascii_alphanumeric())
                    || (prev.is_ascii_alphanumeric() && han(c));
                if mixed
                    || (pending_space
                        && prev.is_ascii()
                        && !prev.is_whitespace()
                        && c.is_ascii_alphanumeric())
                {
                    text.push(' ');
                }
            }
            pending_space = false;
            text.push(c);
        }
        // Accept punctuation-only output, never model-generated substitutions.
        if let Some(restored) = self.punctuation.and_then(|p| p.restore(&text)) {
            let lexical = |s: &str| {
                s.chars()
                    .filter(|c| {
                        !matches!(
                            c,
                            '，' | '。'
                                | '！'
                                | '？'
                                | '；'
                                | '：'
                                | ','
                                | '.'
                                | '!'
                                | '?'
                                | ';'
                                | ':'
                        )
                    })
                    .collect::<String>()
            };
            if lexical(&restored) == lexical(&text)
                && !restored.contains('\u{fffd}')
                && restored.len() <= text.len().saturating_mul(4).saturating_add(16)
            {
                return restored;
            }
        }
        // Deterministic fallback: no guessed clause boundaries or question intent.
        if text.chars().next_back().is_some_and(han) {
            text.push('。');
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn conservative_cleanup() {
        let c = OfflineSpeechCleaner::default();
        for (raw, expected) in [
            (
                "嗯，我我我想，那个，使用github和python",
                "我想，使用 github 和 python",
            ),
            ("那个地方", "那个地方。"),
            ("嗯好", "嗯好。"),
            ("人人看看", "人人看看。"),
            ("我想，呃，回家", "我想，回家。"),
            ("  hello   world  ", "hello world"),
            ("hello, world", "hello, world"),
            ("你好,世界!", "你好，世界！"),
            ("版本v1.2", "版本 v1.2"),
            ("", ""),
        ] {
            assert_eq!(c.clean(raw, &[]), expected, "{raw}");
        }
    }
    #[test]
    fn entities_and_idempotence() {
        let c = OfflineSpeechCleaner::default();
        for raw in [
            "https://github.com/x?a=1",
            "A@example.com",
            "v1.2 12:30",
            "￥1,234.50",
            "那个地方，嗯好",
            "啊，那个地方",
            "我想，就是说，回家",
            "我想，然后呢，回家",
        ] {
            let clean = c.clean(raw, &[]);
            assert_eq!(c.clean(&clean, &[]), clean);
            if raw.is_ascii() {
                assert_eq!(clean, raw);
            }
        }
        struct Local;
        impl PunctuationRestorer for Local {
            fn restore(&self, _: &str) -> Option<String> {
                Some("你好！".into())
            }
        }
        assert_eq!(
            OfflineSpeechCleaner {
                punctuation: Some(&Local)
            }
            .clean("你好", &[]),
            "你好！"
        );
    }
    #[test]
    fn short_utterance_latency_smoke() {
        let c = OfflineSpeechCleaner::default();
        let start = std::time::Instant::now();
        for _ in 0..10_000 {
            std::hint::black_box(c.clean("嗯，我我我想用github，然后呢，运行python脚本", &[]));
        }
        eprintln!(
            "cleaner short utterance average: {:?}",
            start.elapsed() / 10_000
        );
    }
    #[test]
    fn terminology_and_slot_fallback() {
        let rules = [("github", "GitHub"), ("python", "Python")]
            .into_iter()
            .map(|(pattern, replacement)| CorrectionRule {
                id: pattern.into(),
                pattern: pattern.into(),
                replacement: replacement.into(),
                enabled: true,
                created_at: String::new(),
                source: Default::default(),
            })
            .collect::<Vec<_>>();
        assert_eq!(
            OfflineSpeechCleaner::default().clean("github python", &rules),
            "GitHub Python"
        );
        struct Bad;
        impl PunctuationRestorer for Bad {
            fn restore(&self, _: &str) -> Option<String> {
                Some("幻觉".into())
            }
        }
        assert_eq!(
            OfflineSpeechCleaner {
                punctuation: Some(&Bad)
            }
            .clean("你好", &[]),
            "你好。"
        );
        struct Missing;
        impl PunctuationRestorer for Missing {
            fn restore(&self, _: &str) -> Option<String> {
                None
            }
        }
        assert_eq!(
            OfflineSpeechCleaner {
                punctuation: Some(&Missing)
            }
            .clean("你好", &[]),
            "你好。"
        );
    }
}
