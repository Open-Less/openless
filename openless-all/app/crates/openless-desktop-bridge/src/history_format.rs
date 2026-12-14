//! History search matching, reference token formatting, and time/ordinal formatters.

use serde_json::Value;

pub fn field<'a>(item: &'a Value, key: &str) -> &'a str {
    item[key].as_str().unwrap_or_default()
}

pub fn has_original(item: &Value) -> bool {
    matches!(
        field(item, "source"),
        "selection_polish" | "selection_voice_edit"
    ) && !field(item, "rawTranscript").is_empty()
}

pub fn time_of_day(stamp: &str, locale: &str) -> String {
    let Some((_, time)) = stamp.split_once('T') else {
        return stamp.to_owned();
    };
    let mut clock = time.get(..5).unwrap_or(time).to_owned();
    if locale == "en" {
        if let Some(hour) = clock.get(..2).and_then(|digits| digits.parse::<u32>().ok()) {
            clock = format!(
                "{}{} {}",
                (hour + 11) % 12 + 1,
                &clock[2..],
                if hour < 12 { "AM" } else { "PM" }
            );
        }
    }
    clock
}

pub fn ordinal(index: u64, locale: &str) -> String {
    if !locale.starts_with("zh") || !(1..100).contains(&index) {
        return index.to_string();
    }
    let digits = ["", "一", "二", "三", "四", "五", "六", "七", "八", "九"];
    let ones = digits[(index % 10) as usize];
    match index / 10 {
        0 => ones.to_owned(),
        1 => format!("十{ones}"),
        tens => format!("{}十{ones}", digits[tens as usize]),
    }
}

pub fn record_matches(item: &Value, query: &str) -> bool {
    if ["finalText", "rawTranscript"]
        .iter()
        .filter_map(|key| item.get(key).and_then(Value::as_str))
        .any(|value| value.to_lowercase().contains(query))
    {
        return true;
    }
    item.get("references")
        .and_then(Value::as_array)
        .is_some_and(|references| {
            references.iter().any(|reference| {
                ["text", "url", "name"]
                    .iter()
                    .filter_map(|key| reference.get(key).and_then(Value::as_str))
                    .any(|value| value.to_lowercase().contains(query))
            })
        })
}

pub fn format_referenced_text(
    text: &str,
    references: Option<&Value>,
    locale: &str,
    image_label_template: &str,
) -> String {
    let Some(references) = references.and_then(Value::as_array) else {
        return text.to_owned();
    };
    let mut formatted = text.to_owned();
    let mut image_number = 0_u64;
    for reference in references {
        if reference.get("kind").and_then(Value::as_str) != Some("image") {
            continue;
        }
        image_number += 1;
        let Some(token) = reference
            .get("renderedToken")
            .and_then(Value::as_str)
            .filter(|token| !token.is_empty())
        else {
            continue;
        };
        let index = reference
            .get("imageIndex")
            .and_then(Value::as_u64)
            .filter(|index| *index > 0)
            .unwrap_or(image_number);
        let label = image_label_template.replace("{{index}}", &ordinal(index, locale));
        formatted = formatted.replace(token, &format!("[{label}]"));
    }
    formatted
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn matches_references_and_formats_chinese_ordinals() {
        assert_eq!(ordinal(12, "zh-CN"), "十二");
        assert_eq!(ordinal(12, "en"), "12");
        assert_eq!(time_of_day("2026-12-14T15:04:00Z", "en"), "3:04 PM");
        let item = json!({
            "finalText": "hello",
            "references": [{ "kind": "image", "name": "diagram.png", "renderedToken": "{{img1}}" }]
        });
        assert!(record_matches(&item, "diagram"));
        let replaced = format_referenced_text(
            "Look at {{img1}}",
            item.get("references"),
            "zh-CN",
            "图片{{index}}",
        );
        assert_eq!(replaced, "Look at [图片一]");
    }
}
