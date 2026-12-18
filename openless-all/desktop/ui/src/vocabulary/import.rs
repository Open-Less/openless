use super::*;
use anyhow::{Result, ensure};
use calamine::{Data, Reader, Xlsx};
use std::{
    io::{Cursor, Read},
    path::Path,
};

struct Sheet {
    name: String,
    rows: Vec<Vec<String>>,
}

#[derive(Default)]
pub(super) struct Import {
    generation: u64,
    sheets: Vec<Sheet>,
    page: usize,
    column: usize,
    header: bool,
    json: bool,
    loading: bool,
}

fn load(path: &Path) -> Result<Vec<Sheet>> {
    const MAX: u64 = 10 * 1024 * 1024;
    let file = std::fs::File::open(path)?;
    ensure!(
        file.metadata()?.is_file() && file.metadata()?.len() <= MAX,
        "Invalid vocabulary file"
    );
    let mut bytes = Vec::new();
    file.take(MAX + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX, "File too large");
    let ext = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_lowercase();
    if ext == "xlsx" {
        let mut zip = zip::ZipArchive::new(Cursor::new(&bytes))?;
        let mut remaining = 96 * 1024 * 1024u64;
        for i in 0..zip.len() {
            remaining = remaining
                .checked_sub(zip.by_index_raw(i)?.size())
                .ok_or_else(|| anyhow::anyhow!("Workbook exceeds expanded size limit"))?;
        }
        let mut book = Xlsx::new(Cursor::new(bytes))?;
        let mut sheets = vec![];
        for name in book.sheet_names() {
            let range = book.worksheet_range(&name)?;
            let rows = range
                .rows()
                .map(|row| {
                    row.iter()
                        .map(|cell| match cell {
                            Data::String(s) => s.clone(),
                            _ => String::new(),
                        })
                        .collect()
                })
                .collect();
            sheets.push(Sheet { name, rows });
        }
        ensure!(!sheets.is_empty(), "Workbook contains no sheets");
        return Ok(sheets);
    }
    ensure!(ext == "csv", "Expected CSV or XLSX");
    let text = match std::str::from_utf8(&bytes) {
        Ok(v) => std::borrow::Cow::Borrowed(v),
        Err(_) => encoding_rs::GB18030
            .decode_without_bom_handling_and_without_replacement(&bytes)
            .ok_or_else(|| anyhow::anyhow!("Unknown CSV encoding"))?,
    };
    let mut csv = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(text.as_bytes());
    let mut rows = Vec::new();
    for record in csv.records() {
        rows.push(record?.iter().map(String::from).collect());
    }
    Ok(vec![Sheet {
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string(),
        rows,
    }])
}

impl Import {
    fn words(
        &self,
        text: &str,
        existing: &[DictionaryEntry],
    ) -> Result<(Vec<String>, usize), &'static str> {
        let mut keys = existing
            .iter()
            .map(|r| r.phrase.trim().to_lowercase())
            .collect::<HashSet<_>>();
        let values: Vec<_> = if let Some(sheet) = self.sheets.get(self.page) {
            sheet
                .rows
                .iter()
                .skip(self.header as usize)
                .map(|row| row.get(self.column).cloned().unwrap_or_default())
                .collect()
        } else if self.json {
            if text.trim().is_empty() {
                return Ok((vec![], 0));
            }
            serde_json::from_str::<Vec<String>>(text).map_err(|_| "vocabGroups.invalidJson")?
        } else {
            if text.contains('\t') {
                return Err("vocabGroups.invalidPaste");
            }
            text.replace("\r\n", "\n")
                .replace('\r', "\n")
                .lines()
                .map(String::from)
                .collect()
        };
        let count = values.len();
        let words = values
            .into_iter()
            .filter_map(|value| {
                let phrase = value.trim();
                (!phrase.is_empty()
                    && !phrase.contains(['\r', '\n'])
                    && keys.insert(phrase.to_lowercase()))
                .then(|| phrase.to_owned())
            })
            .collect::<Vec<_>>();
        let skipped = count - words.len();
        Ok((words, skipped))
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
        self.dialog(
            self.t("vocabGroups.import"),
            self.lang
                .fmt("vocabGroups.importTarget", &[("name", name.to_string())]),
            self.t("vocabGroups.confirmImport"),
            vec![Field::new(self.t("vocabGroups.lines"), "").lines(5)],
            w,
            cx,
            move |s, values, _, cx| {
                if s.vocabulary.batch.loading {
                    return;
                }
                match s
                    .vocabulary
                    .batch
                    .words(&values[0], &s.vocabulary.data.words)
                {
                    Ok((words, skipped)) => s.append_words(group.clone(), words, skipped, cx),
                    Err(key) => s.problem(s.t(key), cx),
                }
            },
        );
        self.dialog_content(|s, cx| {
            let p = s.p;
            let l = s.lang;
            let import = &s.vocabulary.batch;
            let file = !import.sheets.is_empty();
            let segments = p.segments();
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
                            .on_press(s.click(cx, |s, _, cx| s.import_file(cx))),
                    ),
            );
            if import.loading {
                return extra.child(label(l.t("common.loading"), 13., p.muted));
            }
            if let Some(page) = import.sheets.get(import.page) {
                let width = page.rows.iter().map(|r| r.len()).max().unwrap_or(0);
                let name = |i: usize| {
                    l.fmt(
                        "vocabGroups.columnNumber",
                        &[("number", (i + 1).to_string())],
                    )
                };
                extra = extra.child(
                    row()
                        .gap(dp(8.))
                        .flex_wrap()
                        .child(
                            s.picker(
                                "sheet",
                                page.name.clone(),
                                import
                                    .sheets
                                    .iter()
                                    .enumerate()
                                    .map(|(i, sheet)| (sheet.name.clone().into(), i == import.page))
                                    .collect(),
                                cx,
                                |s, i, _, cx| {
                                    s.vocabulary.batch.page = i;
                                    s.vocabulary.batch.column = 0;
                                    cx.notify();
                                },
                            ),
                        )
                        .child(
                            s.picker(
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
                                            format!(
                                                "{}   {}",
                                                name(i),
                                                head.chars().take(36).collect::<String>()
                                            )
                                            .into(),
                                            i == import.column,
                                        )
                                    })
                                    .collect(),
                                cx,
                                |s, i, _, cx| {
                                    s.vocabulary.batch.column = i;
                                    cx.notify();
                                },
                            ),
                        )
                        .child(
                            row()
                                .id("skip-header")
                                .cursor_pointer()
                                .gap(dp(6.))
                                .child(p.check(import.header))
                                .child(label(l.t("vocabGroups.skipHeader"), 13., p.text))
                                .on_press(s.click(cx, |s, _, cx| {
                                    s.vocabulary.batch.header = !s.vocabulary.batch.header;
                                    cx.notify();
                                })),
                        ),
                );
            }
            match import.words(&s.form_text(0, cx), &s.vocabulary.data.words) {
                Ok((words, skipped)) => extra
                    .child(label(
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
                        .line_clamp(4),
                    ),
                Err(key) => extra.child(paragraph(l.t(key), 13., p.red)),
            }
        });
    }

    fn import_file(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(self.t("vocabGroups.file")),
            file_extensions: Vec::new(),
        });
        let serial = self.modal_id();
        self.vocabulary.batch.generation += 1;
        let generation = self.vocabulary.batch.generation;
        self.vocabulary.batch.loading = true;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = match picker.await {
                Ok(Ok(Some(mut paths))) if !paths.is_empty() => {
                    let path = paths.remove(0);
                    Some(
                        tokio::task::spawn_blocking(move || load(&path))
                            .await
                            .map_err(anyhow::Error::from)
                            .and_then(|r| r),
                    )
                }
                _ => None,
            };
            let _ = view.update(cx, |s, cx| {
                if !s.has_dialog()
                    || serial != s.modal_id()
                    || generation != s.vocabulary.batch.generation
                {
                    return;
                }
                s.vocabulary.batch.loading = false;
                match result {
                    Some(Ok(sheets)) => {
                        s.vocabulary.batch = Import {
                            generation,
                            sheets,
                            ..Default::default()
                        };
                        s.show_fields(false);
                    }
                    Some(Err(_)) => s.problem(s.t("vocabGroups.invalidFile"), cx),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
}
