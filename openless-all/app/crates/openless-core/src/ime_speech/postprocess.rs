//! Self-authored deterministic draft-only text layer. No number/ITN conversion or name guessing.
//! Entities are byte-exact: numeric/ASCII tokens are never rewritten; providers may additionally
//! protect names with UTF-8 byte ranges. Cleanup removes only standalone leading filler tokens.
#[derive(Clone, Copy, Debug, Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    pub punctuation: bool,
    pub remove_fillers: bool,
    pub code_scene: bool,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Output {
    pub raw: String,
    pub text: String,
}
pub fn process(
    raw: &str,
    options: Options,
    final_block: bool,
    entities: &[std::ops::Range<usize>],
) -> Result<Output, &'static str> {
    if raw.len() > 512 * 1024 || entities.len() > 1024 {
        return Err("text limit");
    }
    let mut previous = 0;
    for range in entities {
        if range.start < previous || range.start >= range.end || raw.get(range.clone()).is_none() {
            return Err("invalid entity span");
        }
        previous = range.end;
    }
    let protected =
        |start: usize, end: usize| entities.iter().any(|r| r.start < end && r.end > start);
    let mut start = 0;
    if options.remove_fillers && !options.code_scene {
        // No global replacement: “嗯哼公司”, “那个项目” and repetitions may be names/meaningful.
        loop {
            let tail = &raw[start..];
            let Some((token, _)) = tail.split_once(' ') else {
                break;
            };
            if !matches!(token, "嗯" | "呃" | "额") || protected(start, start + token.len() + 1)
            {
                break;
            }
            start += token.len() + 1;
        }
    }
    let mut text = String::with_capacity(raw.len() + 3);
    let chars: Vec<_> = raw[start..].char_indices().collect();
    for (i, &(offset, c)) in chars.iter().enumerate() {
        let at = start + offset;
        let cjk = |c: char| ('\u{3400}'..='\u{9fff}').contains(&c);
        // Replace punctuation only BETWEEN Han characters: never touch decimals, dates, time,
        // money, URLs, emails, English acronyms or a protected name (including its punctuation).
        let interior = i > 0 && i + 1 < chars.len() && cjk(chars[i - 1].1) && cjk(chars[i + 1].1);
        let replacement = if options.punctuation
            && !options.code_scene
            && interior
            && !protected(at, at + c.len_utf8())
        {
            match c {
                ',' => '，',
                '?' => '？',
                '!' => '！',
                ';' => '；',
                ':' => '：',
                _ => c,
            }
        } else {
            c
        };
        text.push(replacement);
    }
    // No speculative clause insertion on partial hypotheses. Mixed text ending in Latin/digits
    // remains untouched; already punctuated text is idempotent. Preserve trailing whitespace.
    if options.punctuation
        && !options.code_scene
        && final_block
        && text
            .chars()
            .last()
            .is_some_and(|c| ('\u{3400}'..='\u{9fff}').contains(&c))
    {
        text.push(if text.ends_with('吗') || text.ends_with('呢') {
            '？'
        } else {
            '。'
        });
    }
    Ok(Output {
        raw: raw.into(),
        text,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    fn options() -> Options {
        Options {
            punctuation: true,
            remove_fillers: true,
            code_scene: false,
        }
    }
    #[test]
    fn punctuation_cleanup_and_idempotence() {
        let raw = "嗯 呃 你好,今天好吗";
        let out = process(raw, options(), true, &[]).unwrap();
        assert_eq!(out.raw, raw);
        assert_eq!(out.text, "你好，今天好吗？");
        assert_eq!(
            process(&out.text, options(), true, &[]).unwrap().text,
            out.text
        );
        assert_eq!(process("你好", options(), false, &[]).unwrap().text, "你好");
    }
    #[test]
    fn entities_numbers_money_date_time_and_names_exact() {
        for raw in [
            "￥1,234.50",
            "2026-06-01 12:30",
            "OpenAI GPT-4.1",
            "张三的API",
            "那个项目",
            "嗯哼公司",
            "https://a.cn/x?a=1",
            "A@example.com",
        ] {
            let out = process(raw, options(), true, std::slice::from_ref(&(0..raw.len()))).unwrap();
            assert!(out.text.starts_with(raw));
        }
        let raw = "嗯 张三,李四";
        assert_eq!(
            process(raw, options(), false, std::slice::from_ref(&(0..raw.len())))
                .unwrap()
                .text,
            raw
        );
        assert!(process("你好", options(), true, std::slice::from_ref(&(1..3))).is_err());
        assert!(process("你好", options(), true, &[3..6, 0..3]).is_err());
    }
    #[test]
    fn disabled_code_and_mixed_no_silent_itn() {
        let raw = "嗯 三点五万元,API v1.2 12:30";
        assert_eq!(
            process(raw, Options::default(), true, &[]).unwrap().text,
            raw
        );
        assert_eq!(
            process(
                raw,
                Options {
                    code_scene: true,
                    ..options()
                },
                true,
                &[]
            )
            .unwrap()
            .text,
            raw
        );
        assert_eq!(
            process(raw, options(), true, &[]).unwrap().text,
            "三点五万元,API v1.2 12:30"
        );
    }
}
