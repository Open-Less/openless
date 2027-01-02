//! The desktop's display catalog. Parsing and locale fallback happen once on a
//! language change. A substituted value is never interpreted as another template.
extern crate serde_json;
use crate::std::{collections::HashMap, format, include_str, prelude::rust_2024::*};
use serde_json::Value;

pub struct Messages {
    locale: &'static str,
    text: HashMap<String, String>,
    languages: HashMap<String, String>,
    categories: HashMap<String, String>,
}

fn localized(code: &str) -> (&'static str, &'static str) {
    let locale = code.to_ascii_lowercase().replace('_', "-");
    let mut tags = locale.split('-');
    match tags.next().unwrap_or("") {
        "zh" if tags.any(|t| matches!(t, "tw" | "hant" | "mo" | "hk")) => (
            "zh-TW",
            include_str!("../../../../shared/locales/zh-TW.json"),
        ),
        "zh" => (
            "zh-CN",
            include_str!("../../../../shared/locales/zh-CN.json"),
        ),
        "ja" => ("ja", include_str!("../../../../shared/locales/ja.json")),
        "ko" => ("ko", include_str!("../../../../shared/locales/ko.json")),
        "fr" => ("fr", include_str!("../../../../shared/locales/fr.json")),
        "de" => ("de", include_str!("../../../../shared/locales/de.json")),
        "es" => ("es", include_str!("../../../../shared/locales/es.json")),
        _ => ("en", include_str!("../../../../shared/locales/en.json")),
    }
}

fn collect(items: &mut HashMap<String, String>, key: String, value: Value) {
    let child = |part: &str| {
        if key.is_empty() {
            part.to_owned()
        } else {
            format!("{key}.{part}")
        }
    };
    match value {
        Value::String(text) => {
            items.insert(key, text);
        }
        Value::Array(rows) => {
            for (i, row) in rows.into_iter().enumerate() {
                collect(items, child(&i.to_string()), row)
            }
        }
        Value::Object(map) => {
            for (name, row) in map {
                collect(items, child(&name), row)
            }
        }
        _ => {}
    }
}

impl Messages {
    pub fn new(code: &str, supplements: &[(&str, &str)]) -> Self {
        let (locale, input) = localized(code);
        let read =
            |json: &str| serde_json::from_str::<Value>(json).expect("validated desktop resource");
        let mut text = HashMap::new();
        collect(&mut text, String::new(), read(input));
        let desktop = read(include_str!(
            "../../../../shared/locales/desktop-overrides.json"
        ));
        let ledger = read(include_str!("../../../../shared/locales/usage.json"));
        let column = desktop["localeOrder"]
            .as_array()
            .unwrap()
            .iter()
            .position(|v| v == locale)
            .expect("desktop translation");
        for (prefix, source) in [("", &desktop["messages"]), ("ledger.", &ledger)] {
            for (key, options) in source.as_object().unwrap() {
                text.insert(
                    format!("{prefix}{key}"),
                    options[column].as_str().unwrap().into(),
                );
            }
        }
        for (key, source) in desktop["aliases"].as_object().unwrap() {
            text.insert(key.clone(), text[source.as_str().unwrap()].clone());
        }
        for key in desktop["removed"].as_array().unwrap() {
            text.remove(key.as_str().unwrap());
        }
        if let Some((_, extra)) = supplements.iter().find(|(name, _)| *name == locale)
            && let Ok(content) = serde_json::from_str(extra)
        {
            collect(&mut text, String::new(), content);
        }
        let mut languages = HashMap::new();
        let mut labels = read(include_str!(
            "../../../../shared/assets/desktop/languages.json"
        ));
        collect(&mut languages, String::new(), labels[locale].take());
        let apps = read(include_str!(
            "../../../../shared/assets/desktop/app-catalog.json"
        ));
        let categories = apps["categories"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|entry| {
                Some((
                    entry["id"].as_str()?.to_owned(),
                    entry["labels"][locale].as_str()?.to_owned(),
                ))
            })
            .collect();
        Self {
            locale,
            text,
            languages,
            categories,
        }
    }
    pub fn locale(&self) -> &'static str {
        self.locale
    }
    pub fn category(&self, key: &str) -> Option<&str> {
        self.categories.get(key).map(String::as_str)
    }
    pub fn language(&self, language: &str) -> Option<&str> {
        self.languages.get(language).map(String::as_str)
    }
    pub fn message(&self, key: &str, args: &[(&str, String)]) -> String {
        let plural = args
            .iter()
            .find(|(name, _)| *name == "count")
            .and_then(|(_, n)| {
                let form = if n == "1" || (self.locale == "fr" && n == "0") {
                    "one"
                } else {
                    "other"
                };
                self.text.get(&format!("{key}_{form}"))
            });
        let Some(template) = plural.or_else(|| self.text.get(key)) else {
            return key.into();
        };
        if args.is_empty() {
            return template.clone();
        }
        let mut remaining = template.as_str();
        let mut result = String::with_capacity(template.len());
        while let Some((prefix, after)) = remaining.split_once("{{") {
            let Some((arg, tail)) = after.split_once("}}") else {
                break;
            };
            result.push_str(prefix);
            if let Some((_, value)) = args.iter().find(|(name, _)| *name == arg.trim()) {
                result.push_str(value);
            } else {
                result.push_str("{{");
                result.push_str(arg);
                result.push_str("}}");
            }
            remaining = tail;
        }
        result.push_str(remaining);
        result
    }
}
