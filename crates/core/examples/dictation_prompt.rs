//! Offline prompt probe. Reads one transcript on stdin and writes the two
//! actual prompt planes, separated by NUL. No application state or network.
use openless_core::{
    prompt_compose::compose_polish_prompts,
    prompts,
    shared_types::{ChineseScriptPreference, OutputLanguagePreference},
    PolishMode,
};
use std::io::{self, Read};

fn main() -> io::Result<()> {
    let mut speech = String::new();
    io::stdin().read_to_string(&mut speech)?;
    let mode = PolishMode::Light;
    let words = vec!["OpenLess".into(), "GPUI".into(), "WebDAV".into()];
    let context = std::env::var("OPENLESS_PROBE_BEFORE")
        .ok()
        .map(|value| prompts::cursor_context_input(&value, ""));
    let (system, user) = compose_polish_prompts(
        &speech,
        mode,
        &words,
        &prompts::system_prompt(mode),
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
