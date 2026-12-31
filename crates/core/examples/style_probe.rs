//! Offline style-prompt probe. Reads one JSON object on stdin:
//! {"speech": "...", "mode": "light|structured|formal|raw|intent", "stylePrompt": "...", "before": "..."}
//! Writes `system\0user` for the composed prompts. No network or app state.
use openless_core::{
    prompt_compose, prompts,
    shared_types::{ChineseScriptPreference, OutputLanguagePreference},
    style_packs, PolishMode,
};
use serde_json::Value;
use std::io::{self, Read};

fn main() -> io::Result<()> {
    let mut input = String::new();
    io::stdin().read_to_string(&mut input)?;
    let req: Value = serde_json::from_str(&input)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.to_string()))?;
    let speech = req.get("speech").and_then(Value::as_str).unwrap_or("");
    let mode = match req.get("mode").and_then(Value::as_str).unwrap_or("light") {
        "raw" => PolishMode::Raw,
        "structured" => PolishMode::Structured,
        "formal" => PolishMode::Formal,
        _ => PolishMode::Light,
    };
    let default_style = if req.get("mode").and_then(Value::as_str) == Some("intent") {
        style_packs::builtin_intent_pack().prompt
    } else {
        prompts::system_prompt(mode)
    };
    let style = req
        .get("stylePrompt")
        .and_then(Value::as_str)
        .unwrap_or(&default_style);
    let words = vec!["OpenLess".into(), "GPUI".into(), "WebDAV".into()];
    let context = req
        .get("before")
        .and_then(Value::as_str)
        .map(|before| prompts::cursor_context_input(before, ""));
    let (system, user) = prompt_compose::compose_polish_prompts(
        speech,
        mode,
        &words,
        style,
        &[],
        ChineseScriptPreference::Auto,
        OutputLanguagePreference::Auto,
        Some("TextEdit"),
        context.as_deref(),
        false,
    );
    print!("{system}\0{user}");
    Ok(())
}
