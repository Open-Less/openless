//! High-precision opt-in suggestions. Never infer sentiment from an arbitrary suffix.
const INTENTS: &[(&str, &str, &str, &str)] = &[
    ("开心", "kaixin", "happy", "😄"),
    ("高兴", "gaoxing", "glad", "😊"),
    ("加油", "jiayou", "cheer", "💪"),
    ("谢谢", "xiexie", "thanks", "🙏"),
    ("感谢", "ganxie", "thankyou", "🙏"),
    ("好的", "haode", "ok", "👌"),
    ("难过", "nanguo", "sad", "😢"),
    ("伤心", "shangxin", "heartbroken", "💔"),
    ("庆祝", "qingzhu", "party", "🎉"),
    ("恭喜", "gongxi", "congrats", "🎉"),
    ("再见", "zaijian", "bye", "👋"),
    ("你好", "nihao", "hello", "👋"),
    ("晚安", "wanan", "goodnight", "🌙"),
    ("咖啡", "kafei", "coffee", "☕"),
    ("生日", "shengri", "birthday", "🎂"),
    ("厉害", "lihai", "great", "👍"),
    ("哈哈", "haha", "lol", "😂"),
];

pub(crate) fn sentence_key(raw: &str) -> bool {
    INTENTS.iter().any(|&(_, py, _, _)| raw.ends_with(py))
}

pub(crate) fn suggestion(input: &str, top: Option<&str>) -> Option<String> {
    if !input
        .chars()
        .all(|c| c.is_ascii_alphabetic() || super::han(c))
    {
        return None;
    }
    let raw = input.to_ascii_lowercase();
    for &(zh, py, en, symbol) in INTENTS {
        if raw == py || raw == en || top == Some(zh) {
            return Some(symbol.into());
        }
        let Some(text) = top else { continue };
        let positive = text
            .strip_suffix(zh)
            .filter(|_| raw.ends_with(py) || raw.ends_with(zh))
            .or_else(|| text.strip_suffix(en).filter(|_| raw.ends_with(en)));
        if matches!(
            positive,
            Some("我" | "我很" | "很" | "真" | "太" | "非常" | "今天很" | "大家" | "我好")
        ) {
            return Some(format!("{text}{symbol}"));
        }
    }
    None
}
