//! Bounded local U/V candidates. Stroke keys follow h/s/p/n/z = 横竖撇捺折.
use super::calculator;
use crate::ime_pro::Config;

/// Some(empty) reserves a recognized mode even while its input is incomplete/invalid.
/// Explicit modes apply only to full pinyin, keeping double-pinyin and Wubi codes intact.
pub(super) fn candidates(config: &Config, input: &str) -> Option<Vec<String>> {
    if config.scheme != crate::ime_pro::Scheme::Full || config.t9 {
        return None;
    }
    if config.u_mode {
        if let Some(body) = input.strip_prefix('u') {
            return Some(strokes(body));
        }
    }
    if config.v_mode {
        if let Some(body) = input.strip_prefix('v') {
            let mut rows = Vec::new();
            if body.len() > 127 || body.is_empty() {
                return Some(rows);
            }
            if let Some((lower, upper)) = number(body) {
                rows.extend([lower, upper]);
            }
            let expression = if body.ends_with('=') {
                body.to_owned()
            } else {
                format!("{body}=")
            };
            if let Some(value) = calculator::calculate(&expression) {
                if !rows.contains(&value) {
                    rows.push(value);
                }
            }
            return Some(rows);
        }
    }
    None
}

fn strokes(body: &str) -> Vec<String> {
    if body.is_empty() || body.len() > 32 {
        return vec![];
    }
    let mut code = String::new();
    for byte in body.bytes() {
        code.push(match byte {
            b'h' | b'1' => 'h',
            b's' | b'2' => 's',
            b'p' | b'3' => 'p',
            b'n' | b'd' | b'4' => 'n',
            b'z' | b'5' => 'z',
            _ => return vec![],
        });
    }
    // Reuse the attributed Rime stroke dictionary already vendored by the app.
    // Build the immutable index once. Each query examines at most 128 code buckets.
    static INDEX: std::sync::OnceLock<std::collections::BTreeMap<&'static str, Vec<&'static str>>> =
        std::sync::OnceLock::new();
    let index = INDEX.get_or_init(|| {
        let mut index = std::collections::BTreeMap::<&str, Vec<&str>>::new();
        for line in include_str!("../../../../third_party/rime-stroke/stroke.dict.yaml").lines() {
            let mut fields = line.split('\t');
            let (Some(text), Some(code)) = (fields.next(), fields.next()) else {
                continue;
            };
            if text.chars().count() == 1
                && !code.is_empty()
                && code.len() <= 32
                && code.bytes().all(|b| b"hspnz".contains(&b))
            {
                index.entry(code).or_default().push(text);
            }
        }
        index
    });
    const COMMON: &str = "一二三十人大小口日月中木水火土金山上下左右手目田男女子了又白千万";
    let mut rows = Vec::new();
    for (key, values) in index
        .range(code.as_str()..)
        .take_while(|(key, _)| key.starts_with(&code))
        .take(128)
    {
        for text in values {
            rows.push((*key, *text));
        }
    }
    rows.sort_by_key(|(key, text)| {
        let character = text.chars().next().unwrap();
        (
            key.len(),
            COMMON.find(character).unwrap_or(usize::MAX),
            !('\u{4e00}'..='\u{9fff}').contains(&character),
        )
    });
    let mut out = Vec::new();
    for (_, text) in rows {
        if !out.iter().any(|s| s == text) {
            out.push(text.to_owned());
        }
        if out.len() == 20 {
            break;
        }
    }
    out
}

fn number(body: &str) -> Option<(String, String)> {
    if body.len() > 32 {
        return None;
    }
    let (negative, body) = body.strip_prefix('-').map_or((false, body), |s| (true, s));
    let (integer, decimal) = body
        .split_once('.')
        .map_or((body, None), |(a, b)| (a, Some(b)));
    if integer.is_empty()
        || integer.len() > 16
        || !integer.bytes().all(|b| b.is_ascii_digit())
        || decimal.is_some_and(|s| s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let value: u64 = integer.parse().ok()?;
    fn render(mut value: u64, upper: bool) -> String {
        let digits = if upper {
            ['零', '壹', '贰', '叁', '肆', '伍', '陆', '柒', '捌', '玖']
        } else {
            ['零', '一', '二', '三', '四', '五', '六', '七', '八', '九']
        };
        if value == 0 {
            return digits[0].to_string();
        }
        let units = if upper {
            ["", "拾", "佰", "仟"]
        } else {
            ["", "十", "百", "千"]
        };
        let mut groups = Vec::new();
        while value != 0 {
            groups.push(value % 10000);
            value /= 10000;
        }
        let mut out = String::new();
        let mut gap = false;
        for i in (0..groups.len()).rev() {
            let group = groups[i];
            if group == 0 {
                gap = !out.is_empty();
                continue;
            }
            if !out.is_empty() && (gap || group < 1000) {
                out.push(digits[0]);
            }
            let mut zero = false;
            for position in (0..4).rev() {
                let digit = (group / 10u64.pow(position as u32) % 10) as usize;
                if digit == 0 {
                    zero = !out.is_empty();
                    continue;
                }
                if zero && !out.ends_with(digits[0]) {
                    out.push(digits[0]);
                }
                zero = false;
                if !(digit == 1 && position == 1 && out.is_empty() && !upper) {
                    out.push(digits[digit]);
                }
                out.push_str(units[position]);
            }
            out.push_str(["", "万", "亿", "万亿"][i]);
            gap = false;
        }
        out
    }
    let convert = |upper| {
        let mut out = if negative {
            String::from("负")
        } else {
            String::new()
        };
        out.push_str(&render(value, upper));
        if let Some(decimal) = decimal {
            out.push('点');
            let digits = if upper {
                "零壹贰叁肆伍陆柒捌玖"
            } else {
                "零一二三四五六七八九"
            };
            let digits = digits.chars().collect::<Vec<_>>();
            for byte in decimal.bytes() {
                out.push(digits[(byte - b'0') as usize]);
            }
        }
        out
    };
    Some((convert(false), convert(true)))
}

/// Preserve the ordinary first row and reserve the second row for an exact shortcut.
pub(super) fn place_shortcut(output: &mut Vec<String>, raw: &str, text: &str, cap: usize) {
    debug_assert!(cap >= 2);
    output.retain(|s| s != text);
    if output.is_empty() {
        output.push(raw.to_owned());
    }
    output.insert(1, text.to_owned());
    output.truncate(cap);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortcut_is_always_second_and_unique() {
        for rows in [
            vec![],
            vec!["mail"],
            vec!["mail", "普通", "mail"],
            vec!["普通", "mail", "其他"],
        ] {
            let mut output = rows.into_iter().map(str::to_owned).collect();
            place_shortcut(&mut output, "123", "mail", 20);
            assert_eq!(output[1], "mail");
            assert_eq!(output.iter().filter(|s| *s == "mail").count(), 1);
            place_shortcut(&mut output, "123", "mail", 2);
            assert_eq!(output.len(), 2);
            assert_eq!(output[1], "mail");
        }
    }
    #[test]
    fn number_boundaries() {
        for (input, lower, upper) in [
            ("0", "零", "零"),
            ("10", "十", "壹拾"),
            ("101", "一百零一", "壹佰零壹"),
            ("10001", "一万零一", "壹万零壹"),
            ("-12.03", "负十二点零三", "负壹拾贰点零叁"),
        ] {
            assert_eq!(number(input), Some((lower.into(), upper.into())), "{input}");
        }
        for input in ["", ".1", "1.", "1..2", "1e2", "１２", "99999999999999999"] {
            assert!(number(input).is_none(), "{input}");
        }
    }
    #[test]
    fn modes_are_bounded_and_opt_in() {
        let mut config = Config::default();
        assert!(candidates(&config, "v1+2").is_none());
        config.v_mode = true;
        config.u_mode = true;
        assert_eq!(candidates(&config, "v0.1+0.2"), Some(vec!["0.3".into()]));
        for input in ["v", "v1/0", "v1+", "u", "u🙂", "u0"] {
            assert_eq!(candidates(&config, input), Some(vec![]), "{input}");
        }
        assert_eq!(candidates(&config, "uhspn").unwrap()[0], "木");
        assert_eq!(candidates(&config, "u1234").unwrap()[0], "木");
        config.t9 = true;
        assert!(candidates(&config, "u1234").is_none());
    }
}
