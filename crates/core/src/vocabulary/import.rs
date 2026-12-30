//! Vocabulary import accepts pasted lines, JSON strings, or a selected worksheet column.

use super::{unique_phrases, DictionaryEntry};

#[cfg(feature = "vocabulary-files")]
mod files;
#[cfg(feature = "vocabulary-files")]
pub use files::load;

pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportError {
    InvalidPaste,
    InvalidJson,
    InvalidFile,
}

pub enum ImportSource<'a> {
    Lines(&'a str),
    Json(&'a str),
    Column {
        sheet: &'a Sheet,
        column: usize,
        skip_header: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportPreview {
    pub words: Vec<String>,
    pub skipped: usize,
}

impl ImportSource<'_> {
    pub fn preview(self, existing: &[DictionaryEntry]) -> Result<ImportPreview, ImportError> {
        let values: Vec<String> = match self {
            Self::Column {
                sheet,
                column,
                skip_header,
            } => sheet
                .rows
                .iter()
                .skip(usize::from(skip_header))
                .map(|row| row.get(column).cloned().unwrap_or_default())
                .collect(),
            Self::Json(text) if text.trim().is_empty() => Vec::new(),
            Self::Json(text) => serde_json::from_str(text).map_err(|_| ImportError::InvalidJson)?,
            Self::Lines(text) => {
                if text.contains('\t') {
                    return Err(ImportError::InvalidPaste);
                }
                text.replace("\r\n", "\n")
                    .replace('\r', "\n")
                    .lines()
                    .map(String::from)
                    .collect()
            }
        };
        let count = values.len();
        let words = unique_phrases(
            values
                .into_iter()
                .filter(|value| !value.trim().contains(['\r', '\n']))
                .collect(),
            existing.iter().map(|r| r.phrase.as_str()),
        );
        Ok(ImportPreview {
            skipped: count - words.len(),
            words,
        })
    }
}
