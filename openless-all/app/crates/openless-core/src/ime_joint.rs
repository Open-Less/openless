//! Explicit opt-in joint text/emoji suggestions. Rules and labels are authored
//! locally; no proprietary lexicon. Exact text is always retained at rank zero.
pub(crate) mod english;
pub(crate) mod intent;
#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    pub smart_spacing: bool,
    pub emoji: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub text: String,
    pub emoji: bool,
}
/// Canonical names must come from user-approved or licensed vocabulary. Only
/// complete ASCII tokens are case-restored, never substrings, URLs or code.
pub fn joint_candidates(
    text: &str,
    names: &[&str],
    options: Options,
    exact_field: bool,
) -> Vec<Suggestion> {
    let mut result = vec![Suggestion {
        text: text.into(),
        emoji: false,
    }];
    if exact_field
        || text.len() > 4096
        || text.contains(['/', '\\', '.', '_', ':', '='])
        || text.contains('`')
        || text.contains('@')
    {
        return result;
    }
    let mut restored = String::new();
    let mut token = String::new();
    let flush = |token: &mut String, out: &mut String| {
        if !token.is_empty() {
            let name = names.iter().find(|n| n.eq_ignore_ascii_case(token));
            out.push_str(
                name.copied()
                    .or_else(|| english::canonical(&token.to_ascii_lowercase()))
                    .unwrap_or(token),
            );
            token.clear();
        }
    };
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            token.push(c);
        } else {
            flush(&mut token, &mut restored);
            restored.push(c);
        }
    }
    flush(&mut token, &mut restored);
    if options.smart_spacing {
        restored = spaced(&restored);
    }
    if restored != text {
        result.push(Suggestion {
            text: restored.clone(),
            emoji: false,
        });
    }
    if options.emoji {
        // Exact intent matching avoids e.g. “不开心” triggering “开心”.
        let intent = text.trim().to_ascii_lowercase();
        let emojis: &[&str] = match intent.as_str() {
            "开心" | "高兴" | "happy" => &["😊", "😄"],
            "难过" | "伤心" | "sad" => &["😢"],
            "谢谢" | "感谢" | "thanks" => &["🙏"],
            "加油" | "努力" => &["💪"],
            "赞" | "厉害" | "great" => &["👍"],
            "庆祝" | "恭喜" => &["🎉"],
            "再见" | "挥手" | "bye" => &["👋"],
            _ => &[],
        };
        if let Some(text) = intent::suggestion(&intent, Some(&intent)) {
            if !emojis.contains(&text.as_str()) {
                result.push(Suggestion { text, emoji: true });
            }
        }
        for emoji in emojis {
            result.push(Suggestion {
                text: (*emoji).into(),
                emoji: true,
            });
        }
    }
    result
}
/// Fuse already-decoded Chinese/English text with optional variants and emoji.
/// The caller's authoritative first candidate is never moved or rewritten.
/// This returns suggestions, not transaction identities: hosts must issue fresh
/// candidate tokens before exposing a selectable frame.
pub fn co_rank(
    texts: &[&str],
    names: &[&str],
    options: Options,
    exact_field: bool,
    limit: usize,
) -> Vec<Suggestion> {
    let mut result = Vec::new();
    if limit == 0 {
        return result;
    }
    for text in texts.iter().take(256) {
        for candidate in joint_candidates(text, names, options, exact_field) {
            if !result
                .iter()
                .any(|existing: &Suggestion| existing.text == candidate.text)
            {
                result.push(candidate);
                if result.len() == limit {
                    return result;
                }
            }
        }
    }
    result
}
pub(crate) fn spaced(text: &str) -> String {
    let mut spaced = String::with_capacity(text.len());
    let mut previous = None;
    for c in text.chars() {
        if previous.is_some_and(|p: char| {
            (han(p) && c.is_ascii_alphabetic()) || (p.is_ascii_alphabetic() && han(c))
        }) {
            spaced.push(' ');
        }
        spaced.push(c);
        previous = Some(c);
    }
    spaced
}
fn han(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{9fff}' | '\u{20000}'..='\u{323af}')
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_spacing_and_first_slot() {
        let r = joint_candidates(
            "用kotlin写UI",
            &["Kotlin", "UI"],
            Options {
                smart_spacing: true,
                emoji: true,
            },
            false,
        );
        assert_eq!(r[0].text, "用kotlin写UI");
        assert_eq!(r[1].text, "用 Kotlin 写 UI");
        assert_eq!(
            joint_candidates("iPhone 16 Pro", &["iPhone"], Options::default(), false).len(),
            1
        );
    }
    #[test]
    fn fusion_limits_dedup_and_exact_literals() {
        let options = Options {
            smart_spacing: true,
            emoji: true,
        };
        let r = co_rank(&["谢谢", "感谢", "谢谢"], &[], options, false, 8);
        assert_eq!(r[0].text, "谢谢");
        assert_eq!(r.iter().filter(|c| c.text == "🙏").count(), 1);
        assert!(co_rank(&["谢谢"], &[], options, false, 0).is_empty());
        assert_eq!(co_rank(&["谢谢"], &[], options, false, 1).len(), 1);
        for text in ["https://kotlin.dev/中文", "`kotlin`代码", "a@kotlin.dev"] {
            assert_eq!(joint_candidates(text, &["Kotlin"], options, false).len(), 1);
        }
        assert_eq!(
            joint_candidates("用Kotlin写UI", &["Kotlin", "UI"], options, false)[1].text,
            "用 Kotlin 写 UI"
        );
    }
    #[test]
    fn emoji_opt_in_and_negative_intent() {
        assert_eq!(
            joint_candidates("开心", &[], Options::default(), false).len(),
            1
        );
        let r = joint_candidates(
            "开心",
            &[],
            Options {
                emoji: true,
                ..Options::default()
            },
            false,
        );
        assert!(!r[0].emoji);
        assert_eq!(r[1].text, "😊");
        assert_eq!(
            joint_candidates(
                "不开心",
                &[],
                Options {
                    emoji: true,
                    ..Options::default()
                },
                false
            )
            .len(),
            1
        );
        assert_eq!(
            joint_candidates(
                "用kotlin",
                &["Kotlin"],
                Options {
                    smart_spacing: true,
                    emoji: true
                },
                true
            )
            .len(),
            1
        );
    }
}
