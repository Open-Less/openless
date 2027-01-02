//! The replica contains only the ordinary record. Preview pixels are private
//! to this profile, bound to a single record and sequence with authenticated data.
use super::*;
use image::{ImageDecoder, ImageFormat, ImageReader, Limits};
use openless_dictation_contract::MaterialKind;
use std::io::Cursor;

pub(crate) const IMAGE_BYTES: usize = 20 * 1024 * 1024;
pub(crate) const SESSION_BYTES: usize = 100 * 1024 * 1024;
pub(crate) const MAX_ITEMS: usize = 64;
fn code(kind: MaterialKind) -> u8 {
    match kind {
        MaterialKind::Image => 1,
        MaterialKind::File => 2,
        MaterialKind::Directory => 3,
        MaterialKind::Text => 4,
    }
}
fn binding(id: RecordId, seq: u32) -> String {
    format!("history-image/{}/{seq}", id.0)
}

pub(super) fn fingerprint(hash: &mut Sha256, items: &[RetainedMaterial]) -> Db<()> {
    let mut remaining = SESSION_BYTES;
    if items.len() > MAX_ITEMS {
        return Err(Failure::Invalid);
    }
    for item in items {
        if item.sequence == 0 {
            return Err(Failure::Invalid);
        }
        hash.update(item.sequence.to_le_bytes());
        hash.update([code(item.kind), u8::from(item.image.is_some())]);
        if let Some(image) = &item.image {
            if item.kind != MaterialKind::Image || image.len() > IMAGE_BYTES {
                return Err(Failure::Invalid);
            }
            remaining = remaining.checked_sub(image.len()).ok_or(Failure::Invalid)?;
            hash.update((image.len() as u64).to_le_bytes());
            hash.update(image);
        }
    }
    Ok(())
}

// Decode a bounded still frame, discard metadata and encode fresh PNG pixels.
// A corrupt image leaves the caption available without dropping the dictation.
fn sanitize(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.is_empty() || bytes.len() > IMAGE_BYTES {
        return None;
    }
    let format = image::guess_format(bytes).ok()?;
    if !matches!(
        format,
        ImageFormat::Png
            | ImageFormat::Jpeg
            | ImageFormat::WebP
            | ImageFormat::Gif
            | ImageFormat::Tiff
            | ImageFormat::Bmp
    ) {
        return None;
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    let decoder = reader.into_decoder().ok()?;
    let (w, h) = decoder.dimensions();
    if w == 0
        || h == 0
        || w > 8192
        || h > 8192
        || u64::from(w) * u64::from(h) > 24 * 1024 * 1024
        || decoder.total_bytes() > 96 * 1024 * 1024
    {
        return None;
    }
    let img = image::DynamicImage::from_decoder(decoder).ok()?;
    let img = if img.width() > 1024 || img.height() > 1024 {
        img.thumbnail(1024, 1024)
    } else {
        img
    };
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img.into_rgba8())
        .write_to(&mut out, ImageFormat::Png)
        .ok()?;
    (out.get_ref().len() <= 4 * 1024 * 1024).then(|| out.into_inner())
}
pub(crate) fn insert(
    db: &Connection,
    cipher: &XChaCha20Poly1305,
    id: RecordId,
    items: &[RetainedMaterial],
) -> Db<()> {
    let mut remaining = SESSION_BYTES;
    for item in items {
        let preview = item
            .image
            .as_deref()
            .and_then(sanitize)
            .filter(|v| v.len() <= remaining);
        let encrypted = if let Some(bytes) = preview {
            remaining -= bytes.len();
            Some(replica::encrypt(
                cipher,
                binding(id, item.sequence).as_bytes(),
                &bytes,
            )?)
        } else {
            None
        };
        db.execute(
            "INSERT INTO record_material(record,sequence,kind,image) VALUES(?,?,?,?)",
            params![record_key(id), item.sequence, code(item.kind), encrypted],
        )?;
    }
    Ok(())
}

pub(super) fn list(db: &Connection, id: RecordId, rev: Revision) -> Db<Vec<HistoryMaterial>> {
    checked(db, id, rev)?;
    let mut stmt=db.prepare("SELECT sequence,kind,image IS NOT NULL FROM record_material WHERE record=? ORDER BY sequence")?;
    let mut rows = stmt.query([record_key(id)])?;
    let mut out = vec![];
    while let Some(row) = rows.next()? {
        let kind = match row.get::<_, u8>(1)? {
            1 => MaterialKind::Image,
            2 => MaterialKind::File,
            3 => MaterialKind::Directory,
            4 => MaterialKind::Text,
            _ => return Err(Failure::Invalid),
        };
        out.push(HistoryMaterial {
            sequence: row.get(0)?,
            kind,
            available: row.get(2)?,
        });
    }
    Ok(out)
}
pub(super) fn preview(
    store: &Storage,
    db: &Connection,
    id: RecordId,
    rev: Revision,
    seq: u32,
) -> Db<Vec<u8>> {
    checked(db, id, rev)?;
    let encrypted:Vec<u8>=db.query_row("SELECT image FROM record_material WHERE record=? AND sequence=? AND kind=1 AND image IS NOT NULL",
        params![record_key(id),seq],|row|row.get(0)).optional()?.ok_or(Failure::Missing)?;
    store.open_blob(binding(id, seq).as_bytes(), &encrypted)
}
pub(super) fn remove(db: &Connection, id: RecordId, rev: Revision, seq: u32) -> Db<()> {
    checked(db, id, rev)?;
    if db.execute(
        "UPDATE record_material SET image=NULL WHERE record=? AND sequence=? AND kind=1",
        params![record_key(id), seq],
    )? == 0
    {
        return Err(Failure::Missing);
    }
    Ok(())
}
