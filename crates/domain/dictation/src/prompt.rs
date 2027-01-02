//! Speech and selection cross a trust boundary when sent to a model.
pub fn instruction() -> String {
    format!(
        "{}\n{}",
        include_str!("../../../../shared/prompts/speech_role.md").trim(),
        include_str!("../../../../shared/prompts/spoken_fidelity.md").trim()
    )
}

fn envelope(tag: &str, text: &str) -> String {
    let data = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!("<{tag}>{data}</{tag}>")
}

pub fn speech(text: &str) -> String {
    envelope("speech", text)
}

pub fn selected_text(text: &str) -> String {
    envelope("selected_text", text)
}

pub fn history(text: &str) -> String {
    envelope("history", text)
}

/// Remove private reasoning, including an unfinished block in a streamed response.
/// Preserve whitespace outside the blocks for edits of a selected fragment.
pub fn without_reasoning(mut text: &str) -> String {
    let mut visible = String::new();
    while let Some((before, body)) = text.split_once("<think>") {
        visible.push_str(before);
        let Some((_, after)) = body.split_once("</think>") else {
            return visible;
        };
        text = after;
    }
    visible.push_str(text);
    visible
}

pub fn generated(text: &str) -> String {
    let visible = without_reasoning(text);
    let text = visible.trim();
    for (open, close) in [
        ("<translation>", "</translation>"),
        ("<text>", "</text>"),
        ("<result>", "</result>"),
    ] {
        if let Some(inner) = text.strip_prefix(open).and_then(|s| s.strip_suffix(close)) {
            return inner.trim().to_owned();
        }
    }
    text.to_owned()
}
