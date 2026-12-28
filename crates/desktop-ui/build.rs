use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

const LOCALES: [&str; 8] = ["en", "zh-CN", "zh-TW", "ja", "ko", "es", "fr", "de"];
type Catalog = BTreeMap<String, String>;

fn read(path: &str) -> Value {
    println!("cargo:rerun-if-changed={path}");
    serde_json::from_slice(&fs::read(path).unwrap_or_else(|err| panic!("{path}: {err}")))
        .unwrap_or_else(|err| panic!("{path}: {err}"))
}

fn flatten(rows: &mut Catalog, path: &str, value: &Value) {
    match value {
        Value::String(text) => {
            rows.insert(path.to_owned(), text.clone());
        }
        Value::Object(items) => {
            for (key, item) in items {
                let key = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                flatten(rows, &key, item);
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                flatten(rows, &format!("{path}.{index}"), item);
            }
        }
        _ => {}
    }
}

fn catalogs(out: &Path) -> Vec<Catalog> {
    let usage = read("assets/usage.json");
    let desktop = read("assets/desktop.json");
    let catalogs: Vec<_> = LOCALES
        .iter()
        .enumerate()
        .map(|(column, code)| {
            let mut rows = Catalog::new();
            flatten(
                &mut rows,
                "",
                &read(&format!("../../shared/locales/{code}.json")),
            );
            let matrix = desktop.as_object().expect("desktop locale matrix");
            assert_eq!(
                matrix.len(),
                rows.len(),
                "locale key count mismatch: {code}"
            );
            for (key, text) in &mut rows {
                let variants = matrix[key].as_array().expect("desktop locale row");
                assert_eq!(variants.len(), LOCALES.len(), "missing translation: {key}");
                let variant = variants[column].as_str().expect("desktop translation");
                match key.as_str() {
                    "modal.descriptions.general"
                    | "settings.generalPages.capsuleDesc"
                    | "settings.recording.capsuleTranscriptDesc" => *text = variant.into(),
                    _ => assert_eq!(text, variant, "run scripts/locale_matrix.py: {code} {key}"),
                }
            }
            for (key, variants) in usage.as_object().unwrap() {
                let value = variants[column]
                    .as_str()
                    .or_else(|| variants[0].as_str())
                    .expect("missing English label");
                rows.insert(format!("ledger.{key}"), value.to_owned());
            }
            rows.insert(
                "settings.generalPages.capsuleTitle".into(),
                rows["settings.recording.capsuleLabel"].clone(),
            );
            rows.remove("settings.recording.capsuleGroupTitle");
            rows
        })
        .collect();
    // Keep translations in read-only storage. No JSON parsing, map allocation
    // or per-language rebuild when the user changes locale.
    let mut file = BufWriter::new(fs::File::create(out.join("messages.rs")).unwrap());
    writeln!(file, "const CODES: &[&str] = &{LOCALES:?};").unwrap();
    writeln!(
        file,
        "static MESSAGES: &[(&str, [&str; {}])] = &[",
        LOCALES.len()
    )
    .unwrap();
    let keys: BTreeSet<_> = catalogs.iter().flat_map(|rows| rows.keys()).collect();
    for key in keys {
        let default = catalogs[0].get(key).unwrap_or(key);
        let strings: Vec<_> = catalogs
            .iter()
            .map(|rows| rows.get(key).unwrap_or(default))
            .collect();
        writeln!(file, "({key:?}, {strings:?}),").unwrap();
    }
    writeln!(file, "];").unwrap();
    catalogs
}

fn normalize(value: &str) -> String {
    value.nfkc().flat_map(char::to_lowercase).collect()
}

fn settings(out: &Path, catalogs: &[Catalog], os: &str) {
    let mut targets = read("assets/settings.json");
    let entries = targets.as_array_mut().unwrap();
    entries.retain(|item| {
        item["platforms"]
            .as_array()
            .is_none_or(|items| items.iter().any(|p| p == os))
    });
    for item in entries {
        let title = item["titleKey"].as_str().unwrap();
        let section = item["section"].as_str().unwrap();
        let mut keys: Vec<String> = item["searchKeys"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        if let Some(desc) = item["descriptionKey"].as_str() {
            keys.push(desc.to_owned());
        }
        if item["id"] == "" {
            keys.push(format!("modal.searchKeywords.{section}"));
        }
        if item["id"] == "capsule" {
            keys.push("settings.recording.capsuleStyleLabel".into());
            keys.push("settings.recording.capsuleStyleClassic".into());
            keys.push("settings.recording.capsuleStyleSiri".into());
            keys.push("settings.recording.capsuleTranscriptLabel".into());
            keys.push("settings.recording.capsuleTranscriptStyleLabel".into());
            keys.push("settings.recording.capsuleTranscriptStyleAurora".into());
            keys.push("settings.recording.capsuleTranscriptFontSize".into());
            if os != "linux" {
                keys.push("settings.recording.capsuleDisplayModeLabel".into());
            }
        }
        let mut keywords = BTreeSet::new();
        let mut titles = BTreeSet::new();
        if let Some(extra) = item["keywords"].as_str() {
            keywords.insert(normalize(extra));
        }
        for rows in catalogs {
            titles.insert(normalize(&rows[title]));
            keywords.extend(
                keys.iter()
                    .filter_map(|key| rows.get(key))
                    .map(|value| normalize(value)),
            );
        }
        item["titles"] = json!(titles);
        item["keywords"] = Value::String(keywords.into_iter().collect::<Vec<_>>().join(" "));
    }
    fs::write(out.join("settings.json"), targets.to_string()).unwrap();
}

fn languages(out: &Path) {
    let definitions = read("../../shared/contract/language-catalog.json");
    let mut languages = read("assets/languages.json");
    for locale in LOCALES {
        let names = languages[locale].as_object().unwrap();
        let catalog = definitions.as_array().unwrap();
        assert_eq!(names.len(), catalog.len(), "missing language in {locale}");
        let rows: Vec<_> = names
            .iter()
            .map(|(id, display)| {
                let lang = catalog
                    .iter()
                    .find(|v| v["code"] == *id)
                    .expect("unknown language");
                let name = lang["nativeName"].as_str().unwrap();
                let display = display.as_str().unwrap();
                let label = if name == display {
                    name.to_owned()
                } else {
                    format!("{display} · {name}")
                };
                let terms = [display, name, id, lang["asrCode"].as_str().unwrap()]
                    .into_iter()
                    .chain(
                        lang["aliases"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str),
                    )
                    .collect::<Vec<_>>()
                    .join(" ");
                let search: String = terms
                    .nfkd()
                    .filter(|ch| !is_combining_mark(*ch))
                    .flat_map(char::to_lowercase)
                    .collect();
                json!({"nativeName":name,"displayName":display,"label":label,"searchText":search})
            })
            .collect();
        languages[locale] = Value::Array(rows);
    }
    fs::write(out.join("languages.json"), languages.to_string()).unwrap();
}

fn main() {
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    settings(&out, &catalogs(&out), &os);
    languages(&out);
    if os == "macos" {
        let files = ["src/capsule/apple.m", "src/access/surface.m"];
        for file in files {
            println!("cargo:rerun-if-changed={file}");
        }
        cc::Build::new()
            .files(files)
            .flag("-fobjc-arc")
            .compile("openless_panel");
    }
}
