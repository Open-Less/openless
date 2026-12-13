use calamine::{Data, Reader, Xlsx};
use serde_json::{json, Value};
use std::io::{Cursor, Read};
use std::path::Path;

pub(super) fn read(path: &Path, command: &str) -> Result<Value, String> {
    let icon = command == "pick_style_pack_icon";
    let limit = if icon { 256 * 1024 } else { 10 * 1024 * 1024 };
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    if !file
        .metadata()
        .map_err(|error| error.to_string())?
        .is_file()
    {
        return Err("Invalid file selection".into());
    }
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > limit {
        return Err("File size exceeds the import limit".into());
    }
    let extension = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match (icon, extension.as_str()) {
        (true, "svg") => String::from_utf8(bytes)
            .map(Value::String)
            .map_err(|_| "style.pack.iconInvalid".into()),
        (false, "csv") => csv_sheet(path, &bytes),
        (false, "xlsx") => workbook(bytes),
        _ => Err("Unsupported file format".into()),
    }
}

fn csv_sheet(path: &Path, bytes: &[u8]) -> Result<Value, String> {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => std::borrow::Cow::Borrowed(text),
        Err(_) => encoding_rs::GB18030
            .decode_without_bom_handling_and_without_replacement(bytes)
            .ok_or("Invalid CSV encoding")?,
    };
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(text.as_bytes());
    let mut rows = Vec::new();
    for record in reader.records() {
        let record = record.map_err(|error| error.to_string())?;
        rows.push(Value::Array(record.iter().map(Value::from).collect()));
    }
    let mut sheet =
        json!({"name":path.file_name().and_then(|name| name.to_str()).unwrap_or("CSV")});
    sheet["rows"] = Value::Array(rows);
    Ok(Value::Array(vec![sheet]))
}

fn workbook(bytes: Vec<u8>) -> Result<Value, String> {
    let mut book = Xlsx::new(Cursor::new(bytes)).map_err(|error| error.to_string())?;
    let mut sheets = Vec::new();
    for name in book.sheet_names() {
        let range = book
            .worksheet_range(&name)
            .map_err(|error| error.to_string())?;
        let mut rows = Vec::new();
        for row in range.rows() {
            // React imports strings only. Keep blank and numeric cells in
            // place so choosing another column still selects the right data.
            rows.push(Value::Array(
                row.iter()
                    .map(|cell| match cell {
                        Data::String(text) => Value::String(text.clone()),
                        _ => Value::Null,
                    })
                    .collect(),
            ));
        }
        let mut sheet = json!({"name":name});
        sheet["rows"] = Value::Array(rows);
        sheets.push(sheet);
    }
    Ok(Value::Array(sheets))
}
