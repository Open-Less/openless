//! Vocabulary batch import parsing & deduplication decoupled from the egui UI.

use serde_json::Value;
use std::collections::HashSet;

#[derive(Default, Debug, PartialEq, Eq)]
pub struct ImportPreview {
    pub phrases: Vec<String>,
    pub skipped: usize,
    pub invalid: bool,
}

impl ImportPreview {
    pub fn build(
        mode: usize,
        paste: &str,
        json_text: &str,
        rows: &[Value],
        column: usize,
        skip_header: bool,
        existing_words: impl IntoIterator<Item = String>,
    ) -> Self {
        let mut out = Self::default();
        let mut known: HashSet<String> = existing_words
            .into_iter()
            .map(|w| w.trim().to_lowercase())
            .collect();
        let mut add = |value: &str| {
            let phrase = value.trim();
            if phrase.is_empty()
                || phrase.contains(['\r', '\n'])
                || !known.insert(phrase.to_lowercase())
            {
                out.skipped += 1;
            } else {
                out.phrases.push(phrase.to_owned());
            }
        };
        match mode {
            0 if paste.contains('\t') => out.invalid = true,
            0 if !paste.is_empty() => paste
                .replace("\r\n", "\n")
                .split(['\r', '\n'])
                .for_each(add),
            1 if !json_text.trim().is_empty() => {
                match serde_json::from_str::<Vec<String>>(json_text) {
                    Ok(words) => words.iter().for_each(|word| add(word)),
                    Err(_) => out.invalid = true,
                }
            }
            2 => {
                for row in rows.iter().skip(usize::from(skip_header)) {
                    add(row[column].as_str().unwrap_or_default());
                }
            }
            _ => {}
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deduplicates_case_insensitively_and_rejects_tabs() {
        let res = ImportPreview::build(
            0,
            "OpenLess\nopenless\nRust\n",
            "",
            &[],
            0,
            false,
            ["rust".to_owned()],
        );
        assert!(!res.invalid);
        assert_eq!(res.phrases, vec!["OpenLess"]);
        assert_eq!(res.skipped, 3);

        let bad = ImportPreview::build(0, "a\tb", "", &[], 0, false, []);
        assert!(bad.invalid);
    }
}
