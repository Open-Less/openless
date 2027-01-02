//! Style art is always decoded within the release limits. Imports also
//! accept legacy JPEG/WebP assets, while the editor publishes PNG only.
use image::{ImageFormat, ImageReader, Limits};
use std::io::Cursor;

pub const MAX_ICON_BYTES: usize = 64 * 1024;
const EDGE: u32 = 1024;

fn decode(bytes: &[u8], format: ImageFormat) -> Option<image::DynamicImage> {
    if bytes.len() > MAX_ICON_BYTES || image::guess_format(bytes).ok()? != format {
        return None;
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(EDGE);
    limits.max_image_height = Some(EDGE);
    limits.max_alloc = Some(16 * 1024 * 1024);
    let mut input = ImageReader::with_format(Cursor::new(bytes), format);
    input.limits(limits);
    input.decode().ok()
}

pub fn valid_icon(bytes: &[u8]) -> bool {
    decode(bytes, ImageFormat::Png).is_some()
}

pub fn import_icon(bytes: &[u8], extension: &str) -> Option<Vec<u8>> {
    let format = match extension.to_ascii_lowercase().as_str() {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "webp" => ImageFormat::WebP,
        _ => return None,
    };
    let mut image = decode(bytes, format)?;
    if format == ImageFormat::Png {
        return Some(bytes.to_owned());
    }
    // The source may compress more tightly than PNG. Keep a bounded display
    // copy without altering the original installation or import archive.
    loop {
        let mut png = Cursor::new(Vec::new());
        image.write_to(&mut png, ImageFormat::Png).ok()?;
        if png.get_ref().len() <= MAX_ICON_BYTES {
            return Some(png.into_inner());
        }
        let edge = image.width().max(image.height()) / 2;
        if edge == 0 {
            return None;
        }
        image = image.thumbnail(edge, edge);
    }
}
