use super::*;
use openless_core::vocabulary::import::{ImportError, ImportPreview, ImportSource, Sheet, load};
use std::{
    cell::RefCell,
    hash::{DefaultHasher, Hash, Hasher},
};

fn import_message(error: ImportError) -> &'static str {
    match error {
        ImportError::InvalidPaste => "vocabGroups.invalidPaste",
        ImportError::InvalidJson => "vocabGroups.invalidJson",
        ImportError::InvalidFile => "vocabGroups.invalidFile",
    }
}

struct ImportWordsCache {
    key: (u64, usize, usize, bool, bool, u64, usize, u64),
    result: Result<ImportPreview, &'static str>,
}

#[derive(Default)]
pub(crate) struct Import {
    generation: u64,
    pub(crate) sheets: Vec<Sheet>,
    page: usize,
    column: usize,
    header: bool,
    json: bool,
    loading: bool,
    cache: RefCell<Option<ImportWordsCache>>,
}

impl Import {
    fn words(
        &self,
        text: &str,
        existing: &[DictionaryEntry],
    ) -> Result<ImportPreview, &'static str> {
        let mut text_hasher = DefaultHasher::new();
        text.hash(&mut text_hasher);
        let text_hash = text_hasher.finish();
        let mut existing_hasher = DefaultHasher::new();
        existing.len().hash(&mut existing_hasher);
        for entry in existing {
            entry.id.hash(&mut existing_hasher);
            entry.phrase.hash(&mut existing_hasher);
        }
        let existing_hash = existing_hasher.finish();
        let key = (
            self.generation,
            self.page,
            self.column,
            self.header,
            self.json,
            text_hash,
            self.sheets.len(),
            existing_hash,
        );
        if let Some(cached) = self.cache.borrow().as_ref()
            && cached.key == key
        {
            return cached.result.clone();
        }
        let source = if let Some(sheet) = self.sheets.get(self.page) {
            ImportSource::Column {
                sheet,
                column: self.column,
                skip_header: self.header,
            }
        } else if self.json {
            ImportSource::Json(text)
        } else {
            ImportSource::Lines(text)
        };
        let computed = source.preview(existing).map_err(import_message);
        *self.cache.borrow_mut() = Some(ImportWordsCache {
            key,
            result: computed.clone(),
        });
        computed
    }
}

impl Workspace {
    pub(super) fn import_words(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let group = self.vocabulary.data.active.clone();
        let name = self
            .vocabulary
            .data
            .current()
            .map_or_else(|| self.t("vocabGroups.default"), |v| v.name.clone().into());
        let generation = self.vocabulary.batch.generation.wrapping_add(1);
        self.vocabulary.batch = Import {
            generation,
            ..Default::default()
        };
        let spec = crate::ui::DialogSpec::new(
            self.t("vocabGroups.import"),
            self.lang
                .fmt("vocabGroups.importTarget", &[("name", name.to_string())]),
            self.t("vocabGroups.confirmImport"),
        )
        .fields(vec![Field::new(self.t("vocabGroups.lines"), "").lines(5)])
        .content(|s, cx| {
            let p = s.p;
            let l = s.lang;
            let import = &s.vocabulary.batch;
            let file = !import.sheets.is_empty();
            let segments = p.segments("vocab-import-source");
            let mut extra = col().gap(dp(8.)).child(
                segments
                    .track()
                    .children(
                        [("paste", s.t("vocabGroups.paste")), ("json", "JSON".into())]
                            .into_iter()
                            .enumerate()
                            .map(|(i, (id, title))| {
                                segments
                                    .item(id, title, !file && import.json == (i == 1))
                                    .on_press(s.click(cx, move |s, w, cx| {
                                        let b = &mut s.vocabulary.batch;
                                        b.generation += 1;
                                        b.json = i == 1;
                                        b.sheets.clear();
                                        b.loading = false;
                                        s.show_fields(true);
                                        s.form_focus(0, w, cx);
                                        cx.notify();
                                    }))
                            }),
                    )
                    .child(
                        segments
                            .item("file", "CSV / XLSX", file)
                            .on_press(s.click(cx, |s, w, cx| s.import_file(w, cx))),
                    ),
            );
            if import.loading {
                return extra.child(
                    col()
                        .min_h(dp(96.))
                        .justify_center()
                        .child(crate::skeleton::document_lines("vocab-import-skel", p, 3)),
                );
            }
            if let Some(page) = import.sheets.get(import.page) {
                let width = page.rows.iter().map(|r| r.len()).max().unwrap_or(0);
                let name = |i: usize| {
                    l.fmt(
                        "vocabGroups.columnNumber",
                        &[("number", (i + 1).to_string())],
                    )
                };
                extra = extra
                    .child(
                        row()
                            .gap(dp(8.))
                            .child(
                                s.dropdown(
                                    crate::ui::Dropdown::new(
                                        "sheet",
                                        page.name.clone(),
                                        import
                                            .sheets
                                            .iter()
                                            .enumerate()
                                            .map(|(i, sheet)| {
                                                (sheet.name.clone().into(), i == import.page)
                                            })
                                            .collect(),
                                    ),
                                    cx.weak_entity(),
                                    |s, i, _, cx| {
                                        s.vocabulary.batch.page = i;
                                        s.vocabulary.batch.column = 0;
                                        cx.notify();
                                    },
                                ),
                            )
                            .child(
                                s.dropdown(
                                    crate::ui::Dropdown::new(
                                        "column",
                                        name(import.column),
                                        (0..width)
                                            .map(|i| {
                                                let head = page
                                                    .rows
                                                    .first()
                                                    .and_then(|v| v.get(i))
                                                    .cloned()
                                                    .unwrap_or_default();
                                                (
                                                    format!("{}   {}", name(i), head).into(),
                                                    i == import.column,
                                                )
                                            })
                                            .collect(),
                                    ),
                                    cx.weak_entity(),
                                    |s, i, _, cx| {
                                        s.vocabulary.batch.column = i;
                                        cx.notify();
                                    },
                                ),
                            ),
                    )
                    .child(
                        row()
                            .id("skip-header")
                            .checkbox(l.t("vocabGroups.skipHeader"), import.header)
                            .cursor_pointer()
                            .gap(dp(6.))
                            .child(p.check(import.header))
                            .child(label(l.t("vocabGroups.skipHeader"), 13., p.text))
                            .on_press(s.click(cx, |s, _, cx| {
                                s.vocabulary.batch.header = !s.vocabulary.batch.header;
                                cx.notify();
                            })),
                    );
            }
            let preview_slot = match import.words(&s.form_text(0, cx), &s.vocabulary.data.words) {
                Ok(ImportPreview { words, skipped }) => col()
                    .min_h(dp(96.))
                    .gap(dp(6.))
                    .child(p.numeric(
                        l.fmt(
                            "vocabGroups.importSummary",
                            &[
                                ("added", words.len().to_string()),
                                ("skipped", skipped.to_string()),
                            ],
                        ),
                        13.,
                        p.secondary,
                    ))
                    .child(
                        paragraph(
                            words
                                .iter()
                                .take(24)
                                .cloned()
                                .collect::<Vec<_>>()
                                .join("  ·  "),
                            12.,
                            p.muted,
                        )
                        .line_clamp(4)
                        .text_ellipsis(),
                    ),
                Err(key) => col().min_h(dp(96.)).child(paragraph(l.t(key), 13., p.red)),
            };
            extra.child(preview_slot)
        });
        self.dialog(spec, w, cx, move |s, values, _, cx| {
            if s.vocabulary.batch.loading {
                return;
            }
            match s
                .vocabulary
                .batch
                .words(&values[0], &s.vocabulary.data.words)
            {
                Ok(preview) => s.append_words(group.clone(), preview, cx),
                Err(key) => s.problem(s.t(key), cx),
            }
        });
    }

    fn import_file(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.vocabulary.batch.loading {
            return;
        }
        self.vocabulary.batch.generation += 1;
        let generation = self.vocabulary.batch.generation;
        self.pick_path(
            crate::ui::OpenPath::File,
            self.t("vocabGroups.file"),
            w,
            cx,
            move |s, path, _, cx| {
                if generation != s.vocabulary.batch.generation {
                    return;
                }
                s.vocabulary.batch.loading = true;
                cx.notify();
                let serial = s.modal_id();
                s.work(
                    cx,
                    async move { Ok(tokio::task::spawn_blocking(move || load(&path)).await?) },
                    move |s, result, cx| {
                        if !s.has_dialog()
                            || serial != s.modal_id()
                            || generation != s.vocabulary.batch.generation
                        {
                            return;
                        }
                        s.vocabulary.batch.loading = false;
                        match result {
                            Ok(Ok(sheets)) => {
                                s.vocabulary.batch = Import {
                                    generation,
                                    sheets,
                                    ..Default::default()
                                };
                                s.show_fields(false);
                            }
                            Ok(Err(error)) => s.problem(s.t(import_message(error)), cx),
                            Err(error) => s.problem(error.to_string(), cx),
                        }
                    },
                );
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn import_words_cache_invalidates_when_middle_existing_phrase_changes() {
        let entry = |id: &str, phrase: &str| DictionaryEntry {
            id: id.into(),
            phrase: phrase.into(),
            enabled: true,
            hits: 0,
            note: None,
            created_at: String::new(),
        };
        let import = Import::default();
        let mut existing = vec![entry("1", "alpha"), entry("2", "beta"), entry("3", "gamma")];
        assert_eq!(
            import.words("beta\ndelta", &existing),
            Ok(ImportPreview {
                words: vec!["delta".into()],
                skipped: 1
            })
        );
        existing[1].phrase = "omega".into();
        assert_eq!(
            import.words("beta\ndelta", &existing),
            Ok(ImportPreview {
                words: vec!["beta".into(), "delta".into()],
                skipped: 0
            })
        );
    }
}
