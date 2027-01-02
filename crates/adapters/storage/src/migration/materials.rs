//! Import only the image explicitly named in an archived session. Never
//! redraw a reference from its original URL, file path or temporary manifest.
use super::*;
use crate::history::materials::{IMAGE_BYTES, MAX_ITEMS, SESSION_BYTES, insert};
use cap_fs_ext::{DirExt, FollowSymlinks, MetadataExt, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions};
use openless_dictation_contract::MaterialKind;
use openless_history_contract::RetainedMaterial;
use std::{collections::HashSet, io::Read};

fn directory(root: &Path, key: &str) -> Option<Dir> {
    if key.is_empty()
        || key.len() > 128
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return None;
    }
    let profile = Dir::open_ambient_dir(root, cap_std::ambient_authority()).ok()?;
    profile
        .open_dir_nofollow("history-materials")
        .ok()?
        .open_dir_nofollow(key)
        .ok()
}
fn heic_signature(bytes: &[u8]) -> bool {
    if bytes.get(4..8) != Some(b"ftyp") {
        return false;
    }
    let size = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    let Some(header) = bytes.get(..size) else {
        return false;
    };
    let Some(brands) = header.get(16..) else {
        return false;
    };
    let compatible = |brand: &[u8]| matches!(brand, b"heic" | b"heix" | b"hevc" | b"hevx");
    let (brands, tail) = brands.as_chunks::<4>();
    tail.is_empty() && (compatible(&header[8..12]) || brands.iter().any(|b| compatible(b)))
}
fn image(
    dir: &Dir,
    row: &Value,
    remaining: &mut usize,
    heic: Option<&HeicDecoder>,
) -> Option<Vec<u8>> {
    let name = row["storedFile"].as_str()?;
    let (number, ext) = name.strip_prefix("image-")?.split_once('.')?;
    if number.len() > 8 || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let index = number.parse::<u64>().ok()?;
    if index == 0 || (!row["imageIndex"].is_null() && row["imageIndex"].as_u64() != Some(index)) {
        return None;
    }
    let format = match ext {
        "png" => image::ImageFormat::Png,
        "jpg" | "jpeg" => image::ImageFormat::Jpeg,
        "webp" => image::ImageFormat::WebP,
        "gif" => image::ImageFormat::Gif,
        "bmp" => image::ImageFormat::Bmp,
        "tiff" | "tif" => image::ImageFormat::Tiff,
        // The optional decoder produces a PNG subject to the same bounds.
        "heic" => image::ImageFormat::Png,
        _ => return None,
    };
    if !dir.symlink_metadata(name).ok()?.is_file() {
        return None;
    }
    let file = dir
        .open_with(
            name,
            OpenOptions::new().read(true).follow(FollowSymlinks::No),
        )
        .ok()?;
    let meta = file.metadata().ok()?;
    let limit = (*remaining).min(IMAGE_BYTES) as u64;
    if !meta.is_file() || meta.nlink() != 1 || meta.len() == 0 || meta.len() > limit {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 != meta.len() {
        return None;
    }
    let size = bytes.len();
    if ext == "heic" {
        if !heic_signature(&bytes) {
            return None;
        }
        bytes = heic?(&bytes)?;
        if bytes.len() > 4 * 1024 * 1024 {
            return None;
        }
    }
    if bytes.len() > *remaining || image::guess_format(&bytes).ok() != Some(format) {
        return None;
    }
    *remaining -= size.max(bytes.len());
    Some(bytes)
}
pub(super) fn archive(
    db: &Connection,
    cipher: &XChaCha20Poly1305,
    root: &Path,
    key: &str,
    id: RecordId,
    refs: &Value,
    heic: Option<&HeicDecoder>,
) -> Db<()> {
    let Some(rows) = refs.as_array() else {
        return Ok(());
    };
    let mut seen = HashSet::new();
    let mut remaining = SESSION_BYTES;
    let dir = directory(root, key);
    let items = rows
        .iter()
        .take(MAX_ITEMS)
        .filter_map(|row| {
            let kind = match row["kind"].as_str()? {
                "text" | "link" => MaterialKind::Text,
                "image" => MaterialKind::Image,
                "directory" => MaterialKind::Directory,
                "file" => MaterialKind::File,
                _ => return None,
            };
            let sequence = u32::try_from(row["sequence"].as_u64()?).ok()?;
            if sequence == 0 || !seen.insert(sequence) {
                return None;
            }
            let image = if kind == MaterialKind::Image {
                dir.as_ref()
                    .and_then(|root| image(root, row, &mut remaining, heic))
            } else {
                None
            };
            Some(RetainedMaterial {
                sequence,
                kind,
                image,
            })
        })
        .collect::<Vec<_>>();
    insert(db, cipher, id, &items)
}
