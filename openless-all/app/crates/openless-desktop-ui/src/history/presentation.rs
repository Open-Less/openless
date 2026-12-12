use serde_json::Value;

pub(super) fn field<'a>(item: &'a Value, key: &str) -> &'a str {
    item[key].as_str().unwrap_or_default()
}

pub(super) fn original(item: &Value) -> bool {
    matches!(
        field(item, "source"),
        "selection_polish" | "selection_voice_edit"
    ) && !field(item, "rawTranscript").is_empty()
}

pub(crate) fn style_label(item: &Value, view: &crate::View<'_>) -> String {
    let pack = view
        .data("list_style_packs")
        .as_array()
        .and_then(|packs| packs.iter().find(|pack| pack["id"] == item["stylePackId"]))
        .map(|pack| crate::styles::pack_name(pack, view));
    match field(item, "source") {
        "selection_polish" => pack.map_or_else(
            || view.t("history.selectionPolish").to_owned(),
            |name| {
                view.t("history.selectionPolishStyle")
                    .replace("{{style}}", &name)
            },
        ),
        "selection_voice_edit" => view.t("history.selectionVoiceEdit").to_owned(),
        "voice_edit" => view.t("history.voiceEdit").to_owned(),
        _ => pack.unwrap_or_else(|| mode_label(field(item, "mode"), view)),
    }
}

pub(crate) fn clock(item: &Value, view: &crate::View<'_>) -> String {
    let stamp = field(item, "createdAt");
    let Some((date, time)) = stamp.split_once('T') else {
        return stamp.to_owned();
    };
    let mut clock = time.get(..5).unwrap_or(time).to_owned();
    if view.locale == "en" {
        if let Some(hour) = clock.get(..2).and_then(|digits| digits.parse::<u32>().ok()) {
            clock = format!(
                "{}{} {}",
                (hour + 11) % 12 + 1,
                &clock[2..],
                if hour < 12 { "AM" } else { "PM" }
            );
        }
    }
    if view.data("today") == date {
        clock
    } else {
        format!("{} {clock}", date.get(5..).unwrap_or(date))
    }
}

fn ordinal(index: u64, locale: &str) -> String {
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

pub(super) fn record_matches(item: &Value, query: &str) -> bool {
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

pub(super) fn format_referenced_text(
    text: &str,
    references: Option<&Value>,
    view: &crate::View<'_>,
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
        let label = view
            .t("history.copiedImageLabel")
            .replace("{{index}}", &ordinal(index, view.locale));
        formatted = formatted.replace(token, &format!("[{label}]"));
    }
    formatted
}

pub(super) fn record_title(item: &Value, view: &crate::View<'_>) -> String {
    if let Some(text) = item
        .get("finalText")
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
    {
        return format_referenced_text(
            text.trim().lines().next().unwrap_or(text),
            item.get("references"),
            view,
        );
    }
    if let Some(text) = item
        .get("rawTranscript")
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
    {
        return text.lines().next().unwrap_or(text).to_owned();
    }
    match item.get("errorCode").and_then(Value::as_str) {
        Some("recording") => view.t("quickNote.recording").to_owned(),
        Some("cancelled") => view.t("quickNote.cancelledTitle").to_owned(),
        Some(_) => view.t("quickNote.failedTitle").to_owned(),
        None => view.t("quickNote.emptyTitle").to_owned(),
    }
}

pub(crate) fn mode_label(mode: &str, view: &crate::View<'_>) -> String {
    match mode {
        "light" => view.t("style.modes.light.name").to_owned(),
        "structured" => view.t("style.modes.structured.name").to_owned(),
        "formal" => view.t("style.modes.formal.name").to_owned(),
        _ => view.t("style.modes.raw.name").to_owned(),
    }
}

pub(crate) fn format_duration(view: &crate::View<'_>, milliseconds: u64) -> String {
    if milliseconds == 0 {
        return "—".to_owned();
    }
    if milliseconds < 60_000 {
        let mut seconds = milliseconds / 1_000;
        let mut tenths = (milliseconds % 1_000 + 50) / 100;
        if tenths == 10 {
            seconds += 1;
            tenths = 0;
        }
        view.t("common.durationSeconds")
            .replace("{{value}}", &format!("{seconds}.{tenths}"))
    } else {
        let mut minutes = milliseconds / 60_000;
        let mut tenths = (milliseconds % 60_000 + 3_000) / 6_000;
        if tenths == 10 {
            minutes += 1;
            tenths = 0;
        }
        view.t("common.durationMinutes")
            .replace("{{value}}", &format!("{minutes}.{tenths}"))
    }
}
