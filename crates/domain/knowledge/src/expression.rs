//! Preserve only the direction of a formatting change. A lexical edit,
//! ambiguous boundary or potentially sensitive insertion contributes nothing.
use super::*;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

const FEATURES: [ExpressionFeature; 6] = {
    use ExpressionFeature::*;
    [
        LineBreaks,
        Exclamations,
        TerminalPunctuation,
        ListUsage,
        CourteousTone,
        ConciseWording,
    ]
};

struct Shape {
    content: String,
    words: Vec<String>,
    counts: [i32; 6],
}

fn shape(input: &str) -> Option<Shape> {
    if !(12..=16_384).contains(&input.chars().count()) {
        return None;
    }
    let normalized = input
        .nfkc()
        .flat_map(char::to_lowercase)
        .collect::<String>();
    if super::learning::private_text(&normalized) {
        return None;
    }

    static MARKER: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^\s*(?:[-*•]|([1-9][0-9]?)[.)、])\s+").unwrap());
    let mut ordinal = 1;
    let mut valid = true;
    let mut bullets = 0;
    let stripped = normalized
        .lines()
        .map(|line| {
            let Some(capture) = MARKER.captures(line) else {
                return line;
            };
            if let Some(number) = capture.get(1) {
                valid &= number.as_str().parse::<usize>().ok() == Some(ordinal);
                ordinal += 1;
            }
            bullets += 1;
            &line[capture[0].len()..]
        })
        .collect::<Vec<_>>()
        .join("\n");
    let body = if valid && bullets >= 2 {
        &stripped
    } else {
        bullets = 0;
        &normalized
    };
    let politeness = body.matches("您好").count() + body.matches("谢谢您").count();
    let verbose = body.matches("请你帮忙").count() + body.matches("请帮忙").count();
    let plain = body
        .replace("您好", "你好")
        .replace("谢谢您", "谢谢你")
        .replace("请你帮忙", "请")
        .replace("请帮忙", "请");
    let content = plain
        .chars()
        .filter(|c| !c.is_whitespace() && !",.:;!。、".contains(*c))
        .collect();
    let words = plain
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    let counts = [
        input.matches('\n').count() as i32,
        normalized.matches('!').count() as i32,
        i32::from(normalized.trim_end().ends_with(['.', '?', '!', '。'])),
        bullets,
        politeness as i32,
        -(verbose as i32),
    ];
    Some(Shape {
        content,
        words,
        counts,
    })
}
pub fn signal(before: &str, after: &str) -> Option<[i8; 6]> {
    let old = shape(before)?;
    let new = shape(after)?;
    if old.content != new.content || old.words != new.words {
        return None;
    }
    let changes = std::array::from_fn(|i| (new.counts[i] - old.counts[i]).signum() as i8);
    (changes != [0; 6]).then_some(changes)
}

pub fn add(profile: &mut ExpressionProfile, sample: ExpressionSample) -> bool {
    if profile.samples.iter().any(|s| s.record == sample.record) {
        return false;
    }
    profile.samples.push(sample);
    profile.samples.sort_by_key(|s| (s.day, s.record.0));
    if profile.samples.len() > 1024 {
        profile.samples.remove(0);
    }
    true
}
pub fn directions(profile: &ExpressionProfile) -> Vec<ExpressionDirection> {
    FEATURES
        .into_iter()
        .enumerate()
        .filter_map(|(index, feature)| {
            let mut first = i32::MAX;
            let mut last = i32::MIN;
            let mut votes = [0; 2];
            for sample in &profile.samples {
                let value = sample.signals[index];
                if !matches!(value, -1 | 1) {
                    continue;
                }
                votes[usize::from(value > 0)] += 1;
                first = first.min(sample.day);
                last = last.max(sample.day);
            }
            let count = votes[0] + votes[1];
            (count >= 10
                && last.saturating_sub(first) >= 3
                && votes[0].max(votes[1]) * 10 >= count * 7)
                .then_some(ExpressionDirection {
                    feature,
                    more: votes[1] > votes[0],
                })
        })
        .collect()
}
pub fn prompt(profile: &ExpressionProfile) -> Option<String> {
    use ExpressionFeature::*;
    let instructions = directions(profile)
        .into_iter()
        .map(|d| match (d.feature, d.more) {
            (LineBreaks, true) => "用分行来区分不同内容。",
            (LineBreaks, false) => "减少不必要的换行。",
            (Exclamations, true) => "语气合适时使用感叹号。",
            (Exclamations, false) => "避免多余的感叹号。",
            (TerminalPunctuation, true) => "保留句末标点。",
            (TerminalPunctuation, false) => "陈述句末可省略句号，保留必要标点和问号。",
            (ListUsage, true) => "已有并列项目时用列表排版。",
            (ListUsage, false) => "简短的并列事项可直接分行。",
            (CourteousTone, true) => "已有称呼或致谢时使用敬语。",
            (CourteousTone, false) => "已有称呼或致谢时采用日常表达。",
            (ConciseWording, true) => "已有请求语句尽量简洁。",
            (ConciseWording, false) => "保留已有请求中的完整礼貌措辞。",
        })
        .collect::<Vec<_>>();
    (!instructions.is_empty()).then(|| {
        format!(
            "以下排版偏好仅作参考，请优先遵守明确要求并保留原意、事实和语气。\n{}",
            instructions.join("\n")
        )
    })
}
