use openless_desktop_bridge::history_format;
use serde_json::Value;

pub(super) use history_format::{field, has_original as original, ordinal, record_matches};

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

pub(crate) fn time_of_day(item: &Value, view: &crate::View<'_>) -> String {
    history_format::time_of_day(field(item, "createdAt"), view.locale)
}

pub(crate) fn clock(item: &Value, view: &crate::View<'_>) -> String {
    let clock = time_of_day(item, view);
    let Some((date, _)) = field(item, "createdAt").split_once('T') else {
        return clock;
    };
    if view.data("today") == date {
        clock
    } else {
        format!(
            "{} {clock}",
            crate::overview::local_date(date, view.locale, false)
        )
    }
}

pub(super) fn format_referenced_text(
    text: &str,
    references: Option<&Value>,
    view: &crate::View<'_>,
) -> String {
    history_format::format_referenced_text(
        text,
        references,
        view.locale,
        view.t("history.copiedImageLabel"),
    )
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
    let (label, divisor) = if milliseconds < 60_000 {
        ("common.durationSeconds", 1000)
    } else {
        ("common.durationMinutes", 60000)
    };
    let tenths = milliseconds.saturating_add(divisor / 20) / (divisor / 10);
    view.t(label).replace(
        "{{value}}",
        &crate::overview::decimal(tenths as f64 / 10.0, view.locale),
    )
}
