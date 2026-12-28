use super::*;
use anyhow::{Result, ensure};
use std::{
    cell::RefCell,
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    io::{Cursor, Read},
    path::Path,
};

const MAX_EXPANDED_BYTES: u64 = 96 * 1024 * 1024;
const MAX_XML_ENTRY_BYTES: u64 = 32 * 1024 * 1024;
const MAX_XLSX_COLS: usize = 16_384;
const MAX_XLSX_CELLS: usize = 2_000_000;

fn normalize_zip_path(raw: &str) -> String {
    let normalized = raw.replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for seg in normalized.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn read_zip_utf8(zip: &mut zip::ZipArchive<Cursor<&[u8]>>, wanted: &str) -> Result<Option<String>> {
    let needle = normalize_zip_path(wanted);
    let mut matched_index = None;
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i)?;
        if entry
            .name()
            .is_ok_and(|name| normalize_zip_path(&name).eq_ignore_ascii_case(&needle))
        {
            matched_index = Some(i);
            break;
        }
    }
    let Some(index) = matched_index else {
        return Ok(None);
    };
    let entry = zip.by_index(index)?;
    let mut buf = Vec::new();
    entry
        .take(MAX_XML_ENTRY_BYTES + 1)
        .read_to_end(&mut buf)?;
    ensure!(
        buf.len() as u64 <= MAX_XML_ENTRY_BYTES,
        "Workbook XML entry exceeds size limit"
    );
    Ok(Some(String::from_utf8(buf)?))
}

fn collect_xml_text(node: roxmltree::Node<'_, '_>, out: &mut String) {
    for child in node.children() {
        if child.is_element() {
            let name = child.tag_name().name();
            if name == "rPh" {
                continue;
            }
            if name == "t" {
                if let Some(text) = child.text() {
                    out.push_str(text);
                }
            } else {
                collect_xml_text(child, out);
            }
        }
    }
}

fn parse_cell_column(cell_ref: &str) -> Option<usize> {
    let mut col = 0usize;
    let mut saw_alpha = false;
    for byte in cell_ref.bytes() {
        if byte.is_ascii_alphabetic() {
            saw_alpha = true;
            let digit = (byte.to_ascii_uppercase() - b'A') as usize + 1;
            col = col.checked_mul(26)?.checked_add(digit)?;
        } else {
            break;
        }
    }
    saw_alpha.then(|| col - 1)
}

fn parse_xlsx_bytes(bytes: &[u8]) -> Result<Vec<Sheet>> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
    let mut remaining = MAX_EXPANDED_BYTES;
    for i in 0..zip.len() {
        remaining = remaining
            .checked_sub(zip.by_index_raw(i)?.size())
            .ok_or_else(|| anyhow::anyhow!("Workbook exceeds expanded size limit"))?;
    }

    let workbook_xml = read_zip_utf8(&mut zip, "xl/workbook.xml")?
        .ok_or_else(|| anyhow::anyhow!("Missing xl/workbook.xml"))?;
    let rels_xml = read_zip_utf8(&mut zip, "xl/_rels/workbook.xml.rels")?
        .ok_or_else(|| anyhow::anyhow!("Missing xl/_rels/workbook.xml.rels"))?;

    let mut rel_targets: HashMap<String, String> = HashMap::new();
    let rels_doc = roxmltree::Document::parse(&rels_xml)?;
    for node in rels_doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "Relationship")
    {
        if let (Some(id), Some(target)) = (node.attribute("Id"), node.attribute("Target")) {
            let resolved = if target.starts_with('/') || target.starts_with('\\') {
                normalize_zip_path(target)
            } else {
                normalize_zip_path(&format!("xl/{target}"))
            };
            rel_targets.insert(id.to_owned(), resolved);
        }
    }

    let mut shared_strings = Vec::new();
    if let Some(ss_xml) = read_zip_utf8(&mut zip, "xl/sharedStrings.xml")? {
        let ss_doc = roxmltree::Document::parse(&ss_xml)?;
        for si in ss_doc
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "si")
        {
            let mut text = String::new();
            collect_xml_text(si, &mut text);
            shared_strings.push(text);
        }
    }

    let wb_doc = roxmltree::Document::parse(&workbook_xml)?;
    let mut sheet_specs: Vec<(String, String)> = Vec::new();
    for sheet in wb_doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "sheet")
    {
        let Some(name) = sheet.attribute("name") else {
            continue;
        };
        let rel_id = sheet
            .attributes()
            .find(|a| a.name() == "id")
            .map(|a| a.value());
        if let Some(target) = rel_id.and_then(|id| rel_targets.get(id)) {
            sheet_specs.push((name.to_owned(), target.clone()));
        }
    }

    let mut sheets = Vec::with_capacity(sheet_specs.len());
    let mut total_cells = 0usize;
    for (name, target) in sheet_specs {
        let Some(sheet_xml) = read_zip_utf8(&mut zip, &target)? else {
            continue;
        };
        let doc = roxmltree::Document::parse(&sheet_xml)?;
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut max_cols = 0usize;
        if let Some(sheet_data) = doc
            .descendants()
            .find(|n| n.is_element() && n.tag_name().name() == "sheetData")
        {
            for row_node in sheet_data
                .children()
                .filter(|n| n.is_element() && n.tag_name().name() == "row")
            {
                let mut row_cells: Vec<String> = Vec::new();
                let mut next_col = 0usize;
                for cell in row_node
                    .children()
                    .filter(|n| n.is_element() && n.tag_name().name() == "c")
                {
                    let col = cell
                        .attribute("r")
                        .and_then(parse_cell_column)
                        .unwrap_or(next_col);
                    ensure!(col < MAX_XLSX_COLS, "Workbook exceeds maximum column count");
                    next_col = col + 1;
                    let value = match cell.attribute("t") {
                        Some("s") => cell
                            .children()
                            .find(|n| n.is_element() && n.tag_name().name() == "v")
                            .and_then(|n| n.text())
                            .and_then(|t| t.trim().parse::<usize>().ok())
                            .and_then(|idx| shared_strings.get(idx))
                            .cloned()
                            .unwrap_or_default(),
                        Some("inlineStr") => {
                            let mut text = String::new();
                            if let Some(is_node) = cell
                                .children()
                                .find(|n| n.is_element() && n.tag_name().name() == "is")
                            {
                                collect_xml_text(is_node, &mut text);
                            }
                            text
                        }
                        Some("str") => cell
                            .children()
                            .find(|n| n.is_element() && n.tag_name().name() == "v")
                            .and_then(|n| n.text())
                            .unwrap_or_default()
                            .to_owned(),
                        _ => String::new(),
                    };
                    if row_cells.len() <= col {
                        let extra = col + 1 - row_cells.len();
                        total_cells = total_cells
                            .checked_add(extra)
                            .filter(|&n| n <= MAX_XLSX_CELLS)
                            .ok_or_else(|| anyhow::anyhow!("Workbook exceeds cell limit"))?;
                        row_cells.resize(col + 1, String::new());
                    }
                    row_cells[col] = value;
                }
                max_cols = max_cols.max(row_cells.len());
                rows.push(row_cells);
            }
        }
        for row in &mut rows {
            if row.len() < max_cols {
                row.resize(max_cols, String::new());
            }
        }
        sheets.push(Sheet { name, rows });
    }
    ensure!(!sheets.is_empty(), "Workbook contains no sheets");
    Ok(sheets)
}

pub(crate) struct Sheet {
    pub(crate) name: String,
    pub(crate) rows: Vec<Vec<String>>,
}

struct ImportWordsCache {
    key: (u64, usize, usize, bool, bool, u64, usize, u64),
    result: Result<(Vec<String>, usize), &'static str>,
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

fn load(path: &Path) -> Result<Vec<Sheet>> {
    const MAX: u64 = 10 * 1024 * 1024;
    let bytes = openless_application::desktop_files::read_bounded(path, MAX)?;
    let ext = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_lowercase();
    if ext == "xlsx" {
        return parse_xlsx_bytes(&bytes);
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
        let computed = self.compute_words(text, existing);
        *self.cache.borrow_mut() = Some(ImportWordsCache {
            key,
            result: computed.clone(),
        });
        computed
    }

    fn compute_words(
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
            crate::actions::DialogSpec::new(
                self.t("vocabGroups.import"),
                self.lang
                    .fmt("vocabGroups.importTarget", &[("name", name.to_string())]),
                self.t("vocabGroups.confirmImport"),
            )
            .fields(vec![Field::new(self.t("vocabGroups.lines"), "").lines(5)]),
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
                                s.picker(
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
                    );
            }
            let preview_slot = match import.words(&s.form_text(0, cx), &s.vocabulary.data.words) {
                Ok((words, skipped)) => col()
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
                Err(key) => col()
                    .min_h(dp(96.))
                    .child(paragraph(l.t(key), 13., p.red)),
            };
            extra.child(preview_slot)
        });
    }

    fn import_file(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(self.t("vocabGroups.file")),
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn build_xlsx(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(Cursor::new(&mut buf));
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for (name, content) in entries {
                zip.start_file(*name, opts).unwrap();
                zip.write_all(content).unwrap();
            }
            zip.finish().unwrap();
        }
        buf
    }

    #[::core::prelude::v1::test]
    fn parses_shared_inline_formula_and_sparse_xlsx_cells() {
        let bytes = build_xlsx(&[
            (
                "xl/workbook.xml",
                br#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="Terms" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                br#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#,
            ),
            (
                "xl/sharedStrings.xml",
                br#"<?xml version="1.0" encoding="UTF-8"?>
<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <si><t>OpenLess</t></si>
  <si><r><t>GP</t></r><r><t>UI</t></r><rPh sb="0" eb="1"><t>ignored</t></rPh></si>
</sst>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                br#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1">
      <c r="A1" t="s"><v>0</v></c>
      <c r="C1" t="inlineStr"><is><t>InlineTerm</t></is></c>
    </row>
    <row r="2">
      <c r="A2" t="s"><v>1</v></c>
      <c r="B2"><v>42</v></c>
      <c r="C2" t="str"><v>FormulaText</v></c>
    </row>
  </sheetData>
</worksheet>"#,
            ),
        ]);

        let sheets = parse_xlsx_bytes(&bytes).expect("xlsx parses");
        assert_eq!(sheets.len(), 1);
        assert_eq!(sheets[0].name, "Terms");
        assert_eq!(
            sheets[0].rows,
            vec![
                vec!["OpenLess".to_string(), String::new(), "InlineTerm".to_string()],
                vec!["GPUI".to_string(), String::new(), "FormulaText".to_string()],
            ]
        );
    }

    #[::core::prelude::v1::test]
    fn column_ref_parsing_handles_single_and_multi_letter_columns() {
        assert_eq!(parse_cell_column("A1"), Some(0));
        assert_eq!(parse_cell_column("Z99"), Some(25));
        assert_eq!(parse_cell_column("AA1"), Some(26));
        assert_eq!(parse_cell_column("XFD10"), Some(16_383));
        assert_eq!(parse_cell_column("123"), None);
    }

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
        let mut existing = vec![
            entry("1", "alpha"),
            entry("2", "beta"),
            entry("3", "gamma"),
        ];
        assert_eq!(
            import.words("beta\ndelta", &existing),
            Ok((vec!["delta".into()], 1))
        );
        existing[1].phrase = "omega".into();
        assert_eq!(
            import.words("beta\ndelta", &existing),
            Ok((vec!["beta".into(), "delta".into()], 0))
        );
    }
}
