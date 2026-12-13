//! Device-local type and reading preferences used by the desktop renderers.
use serde::{Deserialize, Serialize};
use std::{fs, io::ErrorKind, path::Path};

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Font {
    System,
    Humanist,
    Cjk,
    Serif,
    Song,
    Mono,
    Menlo,
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
struct Fonts {
    ui: Font,
    body: Font,
    title: Font,
    code: Font,
    numbers: Font,
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Width {
    Narrow,
    Comfortable,
    Wide,
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Typography {
    version: u8,
    fonts: Fonts,
    width: Width,
}

pub fn parse(bytes: &[u8]) -> Result<Typography, String> {
    let prefs: Typography = serde_json::from_slice(bytes).map_err(|_| "Invalid typography")?;
    if prefs.version != 1 {
        return Err("Unsupported typography version".into());
    }
    Ok(prefs)
}

pub fn get(dir: &Path) -> Result<Option<Typography>, String> {
    match fs::read(dir.join("typography.json")) {
        Ok(bytes) => parse(&bytes).map(Some),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}
