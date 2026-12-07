//! Bounded daily IME helpers. No clipboard/SMS access, OS edits, logging or persistence here.
use crate::ime_transaction::{DataUse, PrivacyPolicy};
use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputLanguage {
    English,
    Chinese,
}
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateAction {
    Block,
    Lower,
    Pin,
    Unpin,
}
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionKind {
    Clipboard,
    Code,
    Email,
    Url,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct ParsedSuggestion {
    pub kind: SuggestionKind,
    pub text: String,
    pub label: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    PrivacyDenied,
    Limit,
    InvalidInput,
}
fn allowed(p: PrivacyPolicy) -> Result<(), Error> {
    if p.permits(DataUse::LocalCandidates) {
        Ok(())
    } else {
        Err(Error::PrivacyDenied)
    }
}
fn bound(s: &str, n: usize) -> bool {
    s.chars().take(n + 1).count() <= n
}
pub struct PunctuationPlan {
    pub text: String,
    pub caret_back: usize,
    pub skip: usize,
}
pub fn punctuation(
    policy: PrivacyPolicy,
    before: &str,
    after: &str,
    symbol: &str,
    language: InputLanguage,
    pairs: bool,
) -> Result<PunctuationPlan, Error> {
    allowed(policy)?;
    if !bound(before, 128) || !bound(after, 128) || symbol.chars().count() != 1 {
        return Err(Error::Limit);
    }
    let protected = before
        .split_whitespace()
        .last()
        .is_some_and(|s| s.starts_with("http://") || s.starts_with("https://") || s.contains('@'));
    let chinese = matches!(language, InputLanguage::Chinese) && !protected;
    let numeric = before.chars().last().is_some_and(|c| c.is_ascii_digit());
    let symbol = match symbol {
        "，" => ",",
        "。" => ".",
        "：" => ":",
        "；" => ";",
        "？" => "?",
        "！" => "!",
        "（" => "(",
        "）" => ")",
        "【" => "[",
        "】" => "]",
        "“" => "\"",
        "‘" => "'",
        _ => symbol,
    };
    let mapped = if chinese {
        match symbol {
            "," => "，",
            "." if !numeric => "。",
            ":" if !numeric => "：",
            "?" => "？",
            "!" => "！",
            ";" => "；",
            ")" => "）",
            "]" => "】",
            _ => symbol,
        }
    } else {
        symbol
    };
    // Explicit closing key over an existing paired closer only moves the caret once.
    if pairs
        && ((matches!(mapped, ")" | "]" | "}" | "）" | "】" | "”" | "’")
            && after.starts_with(mapped))
            || (mapped == "'" && after.starts_with(if chinese { "’" } else { "'" })))
    {
        return Ok(PunctuationPlan {
            text: String::new(),
            caret_back: 0,
            skip: 1,
        });
    }
    if pairs && !protected {
        let pair = match mapped {
            "(" => Some(if chinese { ("（", "）") } else { ("(", ")") }),
            "[" => Some(if chinese { ("【", "】") } else { ("[", "]") }),
            "{" => Some(("{", "}")),
            "（" => Some(("（", "）")),
            "【" => Some(("【", "】")),
            "\"" => Some(if chinese {
                ("“", "”")
            } else {
                ("\"", "\"")
            }),
            "'" if !before.chars().last().is_some_and(|c| c.is_alphanumeric()) => {
                Some(if chinese { ("‘", "’") } else { ("'", "'") })
            }
            _ => None,
        };
        if let Some((open, close)) = pair {
            if after.starts_with(close) && (mapped == "\"" || mapped == "'") {
                return Ok(PunctuationPlan {
                    text: String::new(),
                    caret_back: 0,
                    skip: 1,
                });
            }
            return Ok(PunctuationPlan {
                text: format!("{open}{close}"),
                caret_back: close.chars().count(),
                skip: 0,
            });
        }
    }
    Ok(PunctuationPlan {
        text: if mapped == "。" && numeric {
            ".".into()
        } else {
            mapped.into()
        },
        caret_back: 0,
        skip: 0,
    })
}
/// Scalar target, but steps are extended graphemes. A selection first collapses in direction.
pub fn cursor_target(doc: &str, start: usize, end: usize, delta: i8) -> Result<usize, Error> {
    if !bound(doc, 4096)
        || start > end
        || end > doc.chars().count()
        || delta == 0
        || delta.unsigned_abs() > 16
    {
        return Err(Error::InvalidInput);
    }
    let mut positions = vec![0];
    let mut count = 0;
    for g in doc.graphemes(true) {
        count += g.chars().count();
        positions.push(count)
    }
    let anchor = if delta > 0 { end } else { start };
    let remaining = delta.unsigned_abs() as usize - usize::from(start != end);
    let base = positions
        .iter()
        .position(|n| *n == anchor)
        .ok_or(Error::InvalidInput)?;
    let index = if delta > 0 {
        (base + remaining).min(positions.len() - 1)
    } else {
        base.saturating_sub(remaining)
    };
    Ok(positions[index])
}
/// Explicit caller-provided clipboard/SMS text only, at most 2048 scalars. Never requests OS
/// permissions or reads clipboard on its own. Parsed values are capped to four per offer.
pub fn parse_suggestions(
    policy: PrivacyPolicy,
    text: &str,
) -> Result<Vec<ParsedSuggestion>, Error> {
    allowed(policy)?;
    if !bound(text, 2048) {
        return Err(Error::Limit);
    }
    let mut result = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let lower = text.to_ascii_lowercase();
    let keyword = ["验证码", "校验码", "verification", "otp", "code"]
        .iter()
        .any(|s| lower.contains(s));
    let chars: Vec<_> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() && result.len() < 4 {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let begin = i;
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1
        }
        let len = i - begin;
        if (4..=8).contains(&len)
            && (keyword || text.trim().chars().all(|c| c.is_ascii_digit()))
            && (!chars.get(i).is_some_and(|c| c.is_ascii_alphabetic()))
            && (!begin
                .checked_sub(1)
                .and_then(|n| chars.get(n))
                .is_some_and(|c| c.is_ascii_alphabetic()))
        {
            let value: String = chars[begin..i].iter().collect();
            if seen.insert(value.clone()) {
                result.push(ParsedSuggestion {
                    kind: SuggestionKind::Code,
                    label: format!("验证码 · {value}"),
                    text: value,
                })
            }
        }
    }
    for raw in text.split_whitespace() {
        if result.len() == 4 {
            break;
        }
        let value = raw.trim_matches(|c: char| {
            matches!(
                c,
                '"' | '\'' | '<' | '>' | '(' | ')' | '，' | '。' | ',' | ';'
            )
        });
        if value.is_empty() || !bound(value, 512) || seen.contains(value) {
            continue;
        }
        let kind = if value.starts_with("https://") || value.starts_with("http://") {
            match url::Url::parse(value) {
                Ok(u)
                    if u.host_str().is_some()
                        && u.username().is_empty()
                        && u.password().is_none() =>
                {
                    Some(SuggestionKind::Url)
                }
                _ => None,
            }
        } else if value.len() <= 254 && value.is_ascii() && value.matches('@').count() == 1 {
            let mut parts = value.split('@');
            let left = parts.next().unwrap_or("");
            let right = parts.next().unwrap_or("");
            if !left.is_empty()
                && !right.is_empty()
                && right.contains('.')
                && !right.starts_with('.')
                && !right.ends_with('.')
                && left
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
                && right
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
            {
                Some(SuggestionKind::Email)
            } else {
                None
            }
        } else {
            None
        };
        if let Some(kind) = kind {
            seen.insert(value.to_owned());
            let short: String = value.chars().take(48).collect();
            result.push(ParsedSuggestion {
                kind,
                text: value.into(),
                label: format!(
                    "{} · {short}",
                    match kind {
                        SuggestionKind::Url => "链接",
                        SuggestionKind::Email => "邮箱",
                        _ => "验证码",
                    }
                ),
            })
        }
    }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ime_transaction::FieldKind;
    fn p() -> PrivacyPolicy {
        PrivacyPolicy {
            field: FieldKind::Normal,
            allow_personalization: true,
        }
    }
    #[test]
    fn codes_urls_email_and_limits_are_conservative() {
        let r = parse_suggestions(
            p(),
            "验证码123456 a+b@example.com https://example.com/x 123456",
        )
        .unwrap();
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].text, "123456");
        assert!(parse_suggestions(p(), "phone 13812345678 order 123456")
            .unwrap()
            .is_empty());
        assert!(
            parse_suggestions(p(), "code 123456789 https://user:pass@example.com")
                .unwrap()
                .is_empty()
        );
        assert!(parse_suggestions(p(), &"x".repeat(2049)).is_err());
    }
    #[test]
    fn pair_and_cursor_plans_never_split_graphemes() {
        assert_eq!(
            punctuation(p(), "'hello", "'", "'", InputLanguage::English, true)
                .unwrap()
                .skip,
            1
        );
        let pair = punctuation(p(), "", "", "(", InputLanguage::Chinese, true).unwrap();
        assert_eq!(pair.text, "（）");
        assert_eq!(pair.caret_back, 1);
        assert_eq!(
            punctuation(p(), "hello", ")", ")", InputLanguage::English, true)
                .unwrap()
                .skip,
            1
        );
        assert_eq!(
            punctuation(p(), "v2", "", ".", InputLanguage::Chinese, true)
                .unwrap()
                .text,
            "."
        );
        assert_eq!(
            punctuation(p(), "https://a", "", "/", InputLanguage::Chinese, true)
                .unwrap()
                .text,
            "/"
        );
        assert_eq!(cursor_target("a👩🏽‍💻b", 1, 1, 1).unwrap(), 5);
        assert_eq!(cursor_target("a👩🏽‍💻b", 5, 5, -1).unwrap(), 1);
        assert!(cursor_target("e\u{301}", 1, 1, 1).is_err());
    }
    #[test]
    fn privacy_gate_runs_before_parser_or_pair_logic() {
        for field in [FieldKind::Password, FieldKind::Unknown] {
            let private = PrivacyPolicy {
                field,
                allow_personalization: true,
            };
            assert!(matches!(
                parse_suggestions(private, "验证码123456"),
                Err(Error::PrivacyDenied)
            ));
            assert!(matches!(
                punctuation(private, "", "", "(", InputLanguage::English, true),
                Err(Error::PrivacyDenied)
            ));
        }
    }
}
