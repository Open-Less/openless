//! Match whole numeric runs. Outside explicit numeric contexts, prefer a missed
//! conversion over rewriting a word or guessing a colloquial magnitude.
fn digit(c: char) -> Option<u32> {
    match c {
        '〇' => Some(0),
        '两' => Some(2),
        _ => "零一二三四五六七八九"
            .chars()
            .position(|d| d == c)
            .map(|n| n as u32),
    }
}

fn unit(c: char) -> Option<u32> {
    match c {
        '十' => Some(10),
        '百' => Some(100),
        '千' => Some(1000),
        _ => None,
    }
}

fn digits(s: &str) -> Option<String> {
    s.chars().map(|c| char::from_digit(digit(c)?, 10)).collect()
}

fn integer(s: &str) -> Option<String> {
    if !s.chars().any(|c| unit(c).is_some()) {
        return digits(s);
    }
    let mut total = 0;
    let mut previous = 10000;
    let mut pending = None;
    let mut gap = false;
    // Sentinel marks the ones place. Require explicit zero for skipped places
    // (一百二 could mean 120, not 102).
    for c in s.chars().chain(['\0']) {
        if let Some(n) = digit(c) {
            if pending.is_some() {
                return None;
            }
            if n == 0 {
                if total == 0 || gap {
                    return None;
                }
                gap = true;
            } else {
                pending = Some(n);
            }
            continue;
        }
        if c == '\0' && pending.is_none() && !gap {
            break;
        }
        let place = unit(c).unwrap_or(1);
        if place >= previous || (total != 0 && gap != (place * 10 < previous)) {
            return None;
        }
        let multiplier = pending
            .take()
            .or_else(|| (total == 0 && place == 10).then_some(1))?;
        total += multiplier * place;
        previous = place;
        gap = false;
    }
    Some(total.to_string())
}

fn boundary(c: Option<char>) -> bool {
    c.is_none_or(|c| !c.is_alphanumeric())
}

pub(super) fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let percent = rest.starts_with("百分之");
        let body = rest.strip_prefix("百分之").unwrap_or(rest);
        let tail = body.trim_start_matches(|c| digit(c).is_some() || unit(c).is_some());
        if body.len() == tail.len() {
            out.push(first);
            rest = &rest[first.len_utf8()..];
            continue;
        }
        let whole = &body[..body.len() - tail.len()];
        let fraction = tail.strip_prefix('点').unwrap_or("");
        let after = fraction.trim_start_matches(|c| digit(c).is_some());
        let decimal =
            fraction.len() != after.len() && !after.starts_with(['十', '百', '千', '分', '刻']);
        let next = if decimal { after } else { tail };
        let before = &text[..text.len() - rest.len()];
        let isolated = boundary(before.chars().next_back()) && boundary(next.chars().next());
        let time = tail.starts_with("点半") || tail.starts_with("点钟");
        let labelled = ["编号", "电话", "号码", "验证码"]
            .iter()
            .any(|label| before.ends_with(label));
        let quantity = tail.starts_with([
            '年', '月', '日', '号', '元', '岁', '米', '万', '亿', '个', '件', '人',
        ]);
        let date = (before.ends_with('年') && tail.starts_with('月'))
            || (before.ends_with('月') && tail.starts_with(['日', '号']));
        let len = whole.chars().count();
        let multi = len > 1;
        let sequence = whole.chars().all(|c| digit(c).is_some());
        let eligible = percent
            || decimal
            || time
            || date
            || (whole == "十" && (isolated || tail.starts_with(['个', '件', '元'])))
            || (multi && (isolated || quantity || labelled) && (!sequence || labelled || len >= 3));
        // Single characters are not numbers by default (一个人、周三、十全十美).
        // Guard lexical uses that also match the decimal grammar.
        let protected = ["星期", "周", "礼拜"]
            .iter()
            .any(|prefix| before.ends_with(prefix))
            || ["一点一滴", "一点一点", "一点一划", "一点一线", "三点一线"]
                .iter()
                .any(|phrase| rest.starts_with(phrase))
            || (sequence && multi && whole.contains('两'));
        if let Some(value) = (eligible && !protected).then(|| integer(whole)).flatten() {
            out.push_str(&value);
            if decimal {
                out.push('.');
                out.push_str(
                    &digits(&fraction[..fraction.len() - after.len()]).expect("matched digits"),
                );
            }
            if percent {
                out.push('%');
            }
        } else {
            out.push_str(&rest[..rest.len() - next.len()]);
        }
        rest = next;
    }
    out
}
