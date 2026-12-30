//! Conservative, local-only speech cleanup. Optional numeric ITN, no network calls.
//! Ambiguous repetitions (人人/看看) are retained; only stutter runs of >=3
//! whitelisted function words are compressed. This is not semantic correction.
mod numbers;
use crate::types::CorrectionRule;

/// Optional ~15 MB ct-transformer INT8 adapter. None means absent/unavailable.
/// Implementations must not block on network or change the lexical content.
pub trait PunctuationRestorer: Send + Sync {
    fn restore(&self, text: &str) -> Option<String>;
}

pub struct OfflineSpeechCleaner<'a> {
    pub punctuation: Option<&'a dyn PunctuationRestorer>,
    pub convert_spoken_numbers_to_arabic: bool,
}

impl Default for OfflineSpeechCleaner<'_> {
    fn default() -> Self {
        Self {
            punctuation: None,
            convert_spoken_numbers_to_arabic: true,
        }
    }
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
        // Run ITN after spacing and restoration so neither can split decimal points or units.
        let normalize = |text: String| {
            if self.convert_spoken_numbers_to_arabic {
                numbers::normalize(&text)
            } else {
                text
            }
        };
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
                return normalize(restored);
            }
        }
        // Deterministic fallback: no guessed clause boundaries or question intent.
        let mut text = normalize(text);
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
    fn numeric_itn() {
        let cleaner = OfflineSpeechCleaner::default();
        for (raw, expected) in [
            ("六点三", "6.3"),
            ("零点零五", "0.05"),
            ("一百二十五", "125"),
            ("两千零二十六", "2026"),
            ("三十八", "38"),
            ("十七", "17"),
            ("百分之八十", "80%"),
            ("百分之十二点五", "12.5%"),
            ("二零二六年", "2026年。"),
            ("二零二六年六月三日", "2026年6月3日。"),
            ("十", "10"),
            ("十个人", "10个人。"),
            ("三点半", "3点半。"),
            ("编号零零三八", "编号0038"),
            ("共三十八件，增长百分之零点零五！", "共38件，增长0.05%！"),
        ] {
            assert_eq!(cleaner.clean(raw, &[]), expected, "{raw}");
        }
    }

    #[test]
    fn leaves_words_and_ambiguous_runs_alone() {
        let cleaner = OfflineSpeechCleaner::default();
        for raw in [
            "一心一意",
            "三心二意",
            "四面八方",
            "五湖四海",
            "七上八下",
            "九牛一毛",
            "十全十美",
            "一会儿",
            "一个人",
            "星期三",
            "周三",
            "统一",
            "一定",
            "一般",
            "一直",
            "一起",
            "一点一滴",
            "三点一线",
            "一五一十",
            "三三两两",
            "一百二",
            "十十",
            "一千二百三",
            "周三一个人一起去",
            "十分满意",
        ] {
            assert_eq!(cleaner.clean(raw, &[]), format!("{raw}。"));
        }
    }

    #[test]
    fn numeric_preference_defaults_on_and_can_be_disabled() {
        use crate::shared_types::UserPreferences;
        let mut prefs = UserPreferences::default();
        assert!(prefs.convert_spoken_numbers_to_arabic);
        prefs.convert_spoken_numbers_to_arabic = false;
        let mut saved = serde_json::to_value(&prefs).unwrap();
        assert_eq!(saved["convertSpokenNumbersToArabic"], false);
        let loaded: UserPreferences = serde_json::from_value(saved.clone()).unwrap();
        saved
            .as_object_mut()
            .unwrap()
            .remove("convertSpokenNumbersToArabic");
        let legacy: UserPreferences = serde_json::from_value(saved).unwrap();
        assert!(legacy.convert_spoken_numbers_to_arabic);
        let cleaner = OfflineSpeechCleaner {
            convert_spoken_numbers_to_arabic: loaded.convert_spoken_numbers_to_arabic,
            ..Default::default()
        };
        let raw = "六点三，百分之八十，三十八，二零二六年三点半。";
        assert_eq!(cleaner.clean(raw, &[]), raw);
    }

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
                punctuation: Some(&Local),
                ..Default::default()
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
                punctuation: Some(&Bad),
                ..Default::default()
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
                punctuation: Some(&Missing),
                ..Default::default()
            }
            .clean("你好", &[]),
            "你好。"
        );
    }
}
