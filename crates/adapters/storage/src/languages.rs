//! Legacy working languages and translation targets can be native names.
//! Preserve unknown values in the encrypted source document. Only syntactically
//! valid tags become active, including custom tags absent from the catalog.
use openless_values::LanguageTag;
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Language {
    code: String,
    native_name: String,
    #[serde(default)]
    aliases: Vec<String>,
}
static LANGUAGES: LazyLock<Vec<Language>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../shared/contract/language-catalog.json"
    ))
    .expect("shipped OpenLess language catalog")
});

pub fn tag(raw: &str) -> Option<LanguageTag> {
    let raw = raw.trim();
    if let Some(language) = LANGUAGES.iter().find(|l| {
        l.native_name.eq_ignore_ascii_case(raw)
            || l.code.eq_ignore_ascii_case(raw)
            || l.aliases.iter().any(|s| s == raw && !s.contains('-'))
    }) {
        return Some(LanguageTag(language.code.clone()));
    }
    let mut parts = raw.split('-');
    (raw.len() <= 63
        && parts
            .next()
            .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphabetic()))
        && parts.all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric())))
    .then(|| LanguageTag(raw.to_owned()))
}
