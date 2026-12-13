use anyhow::{Context, Result, ensure};
use roxmltree::{Document, Node, ParsingOptions};
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap},
    fs::File,
    io::{Cursor, Read},
    path::Path,
};
use zip::ZipArchive;

const FILE_LIMIT: u64 = 10 * 1024 * 1024;
const XML_LIMIT: u64 = 64 * 1024 * 1024;
const MAX_COLUMNS: usize = 16_384;
const MAX_ROWS: usize = 1_048_576;

#[derive(Default)]
pub(super) struct Sheet {
    pub name: String,
    pub row_count: usize,
    // Sparse columns preserve Excel coordinates without padding every row to column XFD.
    pub columns: BTreeMap<usize, Vec<(usize, String)>>,
}

impl Sheet {
    pub fn first_column(&self) -> usize {
        self.columns.keys().next().copied().unwrap_or(0)
    }

    pub fn values(&self, column: usize, skip_header: bool) -> impl Iterator<Item = &str> {
        self.columns
            .get(&column)
            .into_iter()
            .flatten()
            .filter(move |(row, _)| !skip_header || *row != 0)
            .map(|(_, text)| text.as_str())
    }

    fn cell(&mut self, row: usize, column: usize, value: String) -> Result<()> {
        ensure!(
            row < MAX_ROWS && column < MAX_COLUMNS,
            "Invalid table dimensions"
        );
        self.row_count = self.row_count.max(row + 1);
        let cells = self.columns.entry(column).or_default();
        if !value.is_empty() {
            cells.push((row, value));
        }
        Ok(())
    }
}

pub(super) fn read_file(path: &Path) -> Result<Vec<Sheet>> {
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    ensure!(metadata.is_file() && metadata.len() <= FILE_LIMIT);
    let mut bytes = Vec::new();
    file.take(FILE_LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= FILE_LIMIT);
    let extension = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if extension == "xlsx" {
        return workbook(&bytes);
    }
    let decoded = match std::str::from_utf8(&bytes) {
        Ok(text) => Cow::Borrowed(text),
        Err(_) if extension == "csv" => encoding_rs::GB18030
            .decode_without_bom_handling_and_without_replacement(&bytes)
            .context("Invalid CSV encoding")?,
        Err(err) => return Err(err.into()),
    };
    let source = decoded.trim_start_matches('\u{feff}');
    let mut sheet = Sheet {
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        ..Default::default()
    };
    match extension.as_str() {
        "csv" => csv(source, &mut sheet)?,
        "json" => {
            for (row, word) in serde_json::from_str::<Vec<String>>(source)?
                .into_iter()
                .enumerate()
            {
                sheet.cell(row, 0, word)?;
            }
        }
        "txt" => {
            for (row, line) in source.lines().enumerate() {
                sheet.cell(row, 0, line.to_owned())?;
            }
        }
        _ => anyhow::bail!("Unsupported vocabulary format"),
    }
    ensure!(sheet.row_count > 0);
    Ok(vec![sheet])
}

fn csv(source: &str, sheet: &mut Sheet) -> Result<()> {
    let mut field = String::new();
    let (mut row, mut column) = (0, 0);
    let mut quoted = false;
    let mut closed = false;
    let mut chars = source.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' if quoted => {
                quoted = false;
                closed = true;
            }
            '"' if field.is_empty() && !closed => quoted = true,
            ',' | '\r' | '\n' if !quoted => {
                sheet.cell(row, column, std::mem::take(&mut field))?;
                closed = false;
                if ch == ',' {
                    column += 1;
                } else {
                    if ch == '\r' && chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    column = 0;
                    row += 1;
                }
            }
            _ => {
                ensure!(!closed && ch != '"', "Invalid CSV quoting");
                field.push(ch);
            }
        }
    }
    ensure!(!quoted);
    if column > 0 || closed || !field.is_empty() {
        sheet.cell(row, column, field)?;
    }
    Ok(())
}

fn part(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    name: &str,
    remaining: &mut u64,
) -> Result<String> {
    let file = archive.by_name(name)?;
    ensure!(file.size() <= *remaining);
    let mut xml = String::new();
    file.take(*remaining + 1).read_to_string(&mut xml)?;
    ensure!(xml.len() as u64 <= *remaining);
    *remaining -= xml.len() as u64;
    Ok(xml)
}

fn parse(xml: &str) -> Result<Document<'_>> {
    Ok(Document::parse_with_options(
        xml,
        ParsingOptions {
            nodes_limit: 1_500_000,
            ..Default::default()
        },
    )?)
}

fn target_path(target: &str) -> Result<String> {
    let mut parts = if target.starts_with('/') {
        Vec::new()
    } else {
        vec!["xl"]
    };
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop().context("Invalid workbook relationship")?;
            }
            name => parts.push(name),
        }
    }
    ensure!(!parts.is_empty());
    Ok(parts.join("/"))
}

fn workbook(bytes: &[u8]) -> Result<Vec<Sheet>> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))?;
    let mut remaining = XML_LIMIT;
    let xml = part(&mut archive, "xl/workbook.xml", &mut remaining)?;
    let book = parse(&xml)?;
    let xml = part(&mut archive, "xl/_rels/workbook.xml.rels", &mut remaining)?;
    let relations = parse(&xml)?;
    let mut worksheets = HashMap::new();
    let mut strings_path = None;
    for rel in relations
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("Relationship"))
    {
        if rel.attribute("TargetMode") == Some("External") {
            continue;
        }
        let Some(target) = rel.attribute("Target") else {
            continue;
        };
        match rel.attribute("Type").and_then(|t| t.rsplit('/').next()) {
            Some("worksheet") => {
                let id = rel
                    .attribute("Id")
                    .context("Missing sheet relationship ID")?;
                worksheets.insert(id, target_path(target)?);
            }
            Some("sharedStrings") => strings_path = Some(target_path(target)?),
            _ => {}
        }
    }
    let strings = if let Some(path) = strings_path {
        let xml = part(&mut archive, &path, &mut remaining)?;
        let table = parse(&xml)?;
        table
            .root_element()
            .children()
            .filter(|n| n.has_tag_name("si"))
            .map(rich_text)
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };

    let mut sheets = Vec::new();
    let mut text_budget = XML_LIMIT as usize;
    let sheet_list = book
        .root_element()
        .children()
        .find(|n| n.has_tag_name("sheets"))
        .context("Missing worksheets")?;
    for item in sheet_list.children().filter(|n| n.has_tag_name("sheet")) {
        let id = item
            .attributes()
            .find(|a| a.name() == "id")
            .context("Missing worksheet ID")?
            .value();
        // Chart sheets have workbook entries but no tabular cells.
        let Some(path) = worksheets.get(id) else {
            continue;
        };
        let xml = part(&mut archive, path, &mut remaining)?;
        let name = item.attribute("name").context("Missing worksheet name")?;
        sheets.push(worksheet(name, &xml, &strings, &mut text_budget)?);
    }
    ensure!(!sheets.is_empty());
    Ok(sheets)
}

// Both inline and shared strings may consist of multiple rich-text runs.
// Exclude phonetic annotations, which repeat the contents in a different script.
fn rich_text(node: Node<'_, '_>) -> String {
    let mut value = String::new();
    for child in node.children().filter(Node::is_element) {
        if child.has_tag_name("t") {
            value.push_str(child.text().unwrap_or_default());
        } else if child.has_tag_name("r") {
            for text in child.children().filter(|n| n.has_tag_name("t")) {
                value.push_str(text.text().unwrap_or_default());
            }
        }
    }
    value
}

fn column_index(reference: &str) -> Result<usize> {
    let mut number = 0usize;
    for byte in reference.bytes().take_while(u8::is_ascii_alphabetic) {
        number = number * 26 + usize::from(byte.to_ascii_uppercase() - b'A' + 1);
        ensure!(number <= MAX_COLUMNS);
    }
    number.checked_sub(1).context("Invalid cell reference")
}

fn worksheet(name: &str, xml: &str, strings: &[String], text_budget: &mut usize) -> Result<Sheet> {
    let doc = parse(xml)?;
    let data = doc
        .root_element()
        .children()
        .find(|n| n.has_tag_name("sheetData"))
        .context("Missing sheet data")?;
    let mut sheet = Sheet {
        name: name.to_owned(),
        ..Default::default()
    };
    let mut next_row = 0;
    for row in data.children().filter(|n| n.has_tag_name("row")) {
        let index = match row.attribute("r") {
            Some(n) => n.parse::<usize>()?.checked_sub(1).context("Invalid row")?,
            None => next_row,
        };
        ensure!(index >= next_row && index < MAX_ROWS);
        next_row = index + 1;
        let mut next_column = 0;
        for cell in row.children().filter(|n| n.has_tag_name("c")) {
            let column = cell
                .attribute("r")
                .map(column_index)
                .transpose()?
                .unwrap_or(next_column);
            ensure!(column >= next_column && column < MAX_COLUMNS);
            next_column = column + 1;
            let raw = cell
                .children()
                .find(|n| n.has_tag_name("v"))
                .and_then(|n| n.text());
            let value = match cell.attribute("t") {
                Some("s") if raw.is_some() => {
                    let id = raw.unwrap_or_default().trim().parse::<usize>()?;
                    let text = strings.get(id).context("Missing shared string")?;
                    ensure!(text.len() <= *text_budget);
                    text.clone()
                }
                Some("inlineStr") => cell
                    .children()
                    .find(|n| n.has_tag_name("is"))
                    .map(rich_text)
                    .unwrap_or_default(),
                Some("str") => raw.unwrap_or_default().to_owned(),
                // The React importer only admits strings, including numbers stored as text.
                _ => String::new(),
            };
            *text_budget = text_budget
                .checked_sub(value.len())
                .context("Worksheet text too large")?;
            sheet.cell(index, column, value)?;
        }
    }
    Ok(sheet)
}
