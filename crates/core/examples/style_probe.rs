//! Read one synthetic request on stdin and emit the actual system and user
//! messages, separated by NUL. This probe never loads app state or calls a model.
use std::io;

use openless_core::{compile_dictation_prompt, prompts, style_packs, PolishMode, PromptCompileRequest};
use serde::Deserialize;

#[derive(Deserialize, Default)]
#[serde(rename_all = "lowercase")]
enum Mode {
    #[default]
    Light,
    Structured,
    Formal,
    Raw,
    Intent,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    speech: String,
    #[serde(default)]
    mode: Mode,
    style_prompt: Option<String>,
    before: Option<String>,
    hotwords: Option<Vec<String>>,
    front_app: Option<String>,
}

fn main() -> io::Result<()> {
    let req: Request = serde_json::from_reader(io::stdin().lock())?;
    let style = req.style_prompt.unwrap_or_else(|| {
        let pack = match req.mode {
            Mode::Light => style_packs::builtin_style_pack_for_mode(PolishMode::Light),
            Mode::Structured => style_packs::builtin_style_pack_for_mode(PolishMode::Structured),
            Mode::Formal => style_packs::builtin_style_pack_for_mode(PolishMode::Formal),
            Mode::Raw => style_packs::builtin_style_pack_for_mode(PolishMode::Raw),
            Mode::Intent => style_packs::builtin_intent_pack(),
        };
        style_packs::style_pack_prompt(&pack, style_packs::StylePromptKind::DictationAsr)
    });
    let words = req
        .hotwords
        .unwrap_or_else(|| vec!["OpenLess".into(), "GPUI".into(), "WebDAV".into()]);
    let context = req
        .before
        .as_deref()
        .map(|before| prompts::cursor_context_input(before, ""));
    let compiled = compile_dictation_prompt(&PromptCompileRequest {
        input_text: &req.speech,
        style_system_prompt: &style,
        hotwords: &words,
        front_app: Some(req.front_app.as_deref().unwrap_or("TextEdit")),
        cursor_context: context.as_deref(),
        ..Default::default()
    });
    print!("{}\0{}", compiled.system, compiled.user);
    Ok(())
}
