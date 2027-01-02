//! Portable v1 style documents. Read named members in memory, never extract to a filesystem.
use super::*;
use StyleExchangeError::{InvalidDocument as Invalid, UnsupportedVersion};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    io::{Cursor, Read, Write},
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};
pub struct StyleArchive;
type Result<T> = std::result::Result<T, StyleExchangeError>;
const CONTENT: usize = 64 * 1024;
const MANIFEST: usize = 32 * 1024;

fn member(zip: &mut ZipArchive<Cursor<&[u8]>>, name: &str, limit: usize) -> Result<String> {
    let mut text = String::new();
    let file = zip.by_name(name).map_err(|_| Invalid)?;
    let size = file.size();
    if size > limit as u64 || !file.is_file() {
        return Err(Invalid);
    }
    file.take(limit as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|_| Invalid)?;
    if text.len() as u64 != size {
        return Err(Invalid);
    }
    Ok(text)
}
fn string<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key].as_str().ok_or(Invalid)
}

impl StyleExchange for StyleArchive {
    fn decode(&self, bytes: &[u8]) -> Result<StyleDocument> {
        if bytes.len() > 512 * 1024 {
            return Err(Invalid);
        }
        let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| Invalid)?;
        if zip.len() > 16 {
            return Err(Invalid);
        }
        let mut names = HashSet::new();
        let mut total = 0;
        for i in 0..zip.len() {
            let file = zip.by_index(i).map_err(|_| Invalid)?;
            let name = std::str::from_utf8(file.name_raw()).map_err(|_| Invalid)?;
            let name = name.strip_suffix('/').unwrap_or(name);
            if (file.is_dir() && file.size() != 0)
                || file.is_symlink()
                || file.encrypted()
                || name.len() > 255
                || name.contains([':', '\\', '\0'])
                || name.split('/').any(|s| matches!(s, "" | "." | ".."))
                || file.size() > 128 * 1024
                || !names.insert(name.to_ascii_lowercase())
            {
                return Err(Invalid);
            }
            total += file.size();
        }
        if total > 256 * 1024 {
            return Err(Invalid);
        }
        let manifest: Value = serde_json::from_str(&member(&mut zip, "manifest.json", MANIFEST)?)
            .map_err(|_| Invalid)?;
        if manifest["schemaVersion"].as_u64().ok_or(Invalid)? != 1 {
            return Err(UnsupportedVersion);
        }
        let prompt = string(&manifest, "promptFile")?;
        let examples = string(&manifest, "examplesFile")?;
        let extension = prompt
            .rsplit_once('.')
            .map(|(_, ext)| ext.to_ascii_lowercase());
        if !matches!(extension.as_deref(), Some("md" | "txt"))
            || !examples.to_ascii_lowercase().ends_with(".json")
            || examples == "manifest.json"
        {
            return Err(Invalid);
        }
        let instruction = member(&mut zip, prompt, CONTENT)?;
        let name = string(&manifest, "name")?.to_owned();
        if name.trim().is_empty() || instruction.trim().is_empty() {
            return Err(Invalid);
        }
        let list: Vec<Value> =
            serde_json::from_str(&member(&mut zip, examples, CONTENT)?).map_err(|_| Invalid)?;
        let examples = list
            .iter()
            .map(|v| {
                Ok(StyleExample {
                    input: string(v, "input")?.into(),
                    output: string(v, "output")?.into(),
                })
            })
            .collect::<Result<_>>()?;
        let output_language = match &manifest["outputLanguage"] {
            Value::Null => None,
            Value::String(lang) if !lang.trim().is_empty() => Some(LanguageTag(lang.clone())),
            _ => return Err(Invalid),
        };
        Ok(StyleDocument {
            name,
            description: string(&manifest, "description")?.into(),
            instruction,
            examples,
            output_language,
        })
    }

    fn encode(&self, d: &StyleDocument) -> Result<Vec<u8>> {
        self.encode_tagged(d, &[])
    }
}

impl StyleArchive {
    pub fn encode_tagged(&self, d: &StyleDocument, tags: &[String]) -> Result<Vec<u8>> {
        if d.name.trim().is_empty()
            || d.instruction.trim().is_empty()
            || d.output_language
                .as_ref()
                .is_some_and(|l| l.0.trim().is_empty())
        {
            return Err(Invalid);
        }
        let manifest=json!({"schemaVersion":1,"id":"portable","version":"1.0.0","baseMode":"light","tags":tags,
            "name":d.name,"description":d.description,"outputLanguage":d.output_language.as_ref().map(|t|&t.0),
            "promptFile":"prompt.md","examplesFile":"examples.json"}).to_string();
        let examples = Value::Array(
            d.examples
                .iter()
                .map(|e| json!({"input":e.input,"output":e.output}))
                .collect(),
        )
        .to_string();
        let mut out = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text, limit) in [
            ("manifest.json", &manifest, MANIFEST),
            ("prompt.md", &d.instruction, CONTENT),
            ("examples.json", &examples, CONTENT),
        ] {
            if text.len() > limit {
                return Err(Invalid);
            }
            out.start_file(name, SimpleFileOptions::default())
                .map_err(|_| Invalid)?;
            out.write_all(text.as_bytes()).map_err(|_| Invalid)?;
        }
        Ok(out.finish().map_err(|_| Invalid)?.into_inner())
    }
}
