use super::*;
use std::ffi::c_void;
type Handle = *mut c_void;
#[link(name = "user32")]
extern "system" {
    fn OpenClipboard(window: Handle) -> i32; fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32; fn SetClipboardData(format: u32, data: Handle) -> Handle;
    fn GetClipboardData(format: u32) -> Handle; fn GetClipboardSequenceNumber() -> u32;
    fn GetClipboardOwner() -> Handle;
    fn RegisterClipboardFormatW(name: *const u16) -> u32;
    fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, width: i32, height: i32, parent: Handle, menu: Handle, instance: Handle, param: Handle) -> Handle;
    fn DestroyWindow(window: Handle) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GlobalAlloc(flags: u32, bytes: usize) -> Handle; fn GlobalFree(memory: Handle) -> Handle;
    fn GlobalLock(memory: Handle) -> *mut u8; fn GlobalUnlock(memory: Handle) -> i32; fn GlobalSize(memory: Handle) -> usize;
}
struct Clipboard;
struct Owner(Handle);
impl Drop for Owner { fn drop(&mut self) { unsafe { DestroyWindow(self.0); } } }
thread_local! { static OWNER: std::cell::RefCell<Option<Owner>> = const { std::cell::RefCell::new(None) }; }
fn create_message_window() -> Result<Owner, String> {
    let class = "STATIC\0".encode_utf16().collect::<Vec<_>>();
    let window = unsafe { CreateWindowExW(0, class.as_ptr(), std::ptr::null(), 0, 0, 0, 0, 0, -3isize as Handle, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
    if window.is_null() { return Err("clipboard owner window unavailable".into()); }
    Ok(Owner(window))
}
fn owner() -> Result<Handle, String> {
    OWNER.with(|owner| {
        let mut owner = owner.borrow_mut();
        if owner.is_none() {
            *owner = Some(create_message_window()?);
        }
        Ok(owner.as_ref().unwrap().0)
    })
}
impl Clipboard {
    fn open() -> Result<Self, String> {
        Self::open_for(owner()?)
    }

    fn open_for(owner: Handle) -> Result<Self, String> {
        for attempt in 0..10 {
            if unsafe { OpenClipboard(owner) } != 0 {
                return Ok(Self);
            }
            if attempt < 9 {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        Err("clipboard unavailable".into())
    }
}
impl Drop for Clipboard { fn drop(&mut self) { unsafe { CloseClipboard(); } } }
unsafe fn format(name: &str) -> u32 { let name = name.encode_utf16().chain(Some(0)).collect::<Vec<_>>(); RegisterClipboardFormatW(name.as_ptr()) }
unsafe fn put(format: u32, bytes: &[u8]) -> Result<(), String> {
    let memory = GlobalAlloc(0x42, bytes.len().max(1)); // GMEM_MOVEABLE | GMEM_ZEROINIT.
    if memory.is_null() { return Err("clipboard allocation failed".into()); }
    let data = GlobalLock(memory);
    if data.is_null() { GlobalFree(memory); return Err("clipboard lock failed".into()); }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len()); GlobalUnlock(memory);
    if SetClipboardData(format, memory).is_null() { GlobalFree(memory); return Err("clipboard write failed".into()); }
    Ok(()) // Windows owns the HGLOBAL only after SetClipboardData succeeds.
}
unsafe fn same(format: u32, expected: &[u8]) -> bool {
    let handle = GetClipboardData(format); if handle.is_null() { return false; }
    let size = GlobalSize(handle); if size < expected.len() || size as u64 > openless_core::dictation_references::MAX_SESSION_BYTES + 4096 { return false; }
    let bytes = GlobalLock(handle); if bytes.is_null() { return false; }
    let matches = std::slice::from_raw_parts(bytes, expected.len()) == expected;
    GlobalUnlock(handle); matches
}
unsafe fn inspect_open(receipt: &Receipt) -> bool {
    let marker_fmt = format(MARKER);
    if marker_fmt == 0
        || GetClipboardSequenceNumber() as u64 != receipt.revision
        || !same(marker_fmt, receipt.token.as_bytes())
    {
        return false;
    }
    let Ok(format_id) = receipt.format.parse() else {
        return false;
    };
    let memory = GetClipboardData(format_id);
    if memory.is_null() {
        return false;
    }
    let size = GlobalSize(memory);
    if size < receipt.size {
        return false;
    }
    let data = GlobalLock(memory);
    if data.is_null() {
        return false;
    }
    let matches = digest(std::slice::from_raw_parts(data, receipt.size)) == receipt.digest;
    GlobalUnlock(memory);
    matches
}
fn write(format_id: u32, bytes: Vec<u8>, expected: Option<u64>) -> Result<Receipt, String> {
    write_after(format_id, bytes, expected, || {})
}
fn write_after(
    format_id: u32,
    bytes: Vec<u8>,
    expected: Option<u64>,
    after_close: impl FnOnce(),
) -> Result<Receipt, String> {
    let owner_hwnd = owner()?;
    let format_name = format_id.to_string();
    let token = marker(&format_name, &bytes);
    let payload_digest = digest(&bytes);
    let size = bytes.len();
    {
        let _clipboard = Clipboard::open_for(owner_hwnd)?;
        unsafe {
            if expected.is_some_and(|r| r != GetClipboardSequenceNumber() as u64) {
                return Err("clipboard ownership changed".into());
            }
            let marker_fmt = format(MARKER);
            if marker_fmt == 0 {
                return Err("clipboard marker unavailable".into());
            }
            if EmptyClipboard() == 0 {
                return Err("clipboard clear failed".into());
            }
            put(format_id, &bytes)?;
            let token_bytes = token.bytes().chain(Some(0)).collect::<Vec<_>>();
            put(marker_fmt, &token_bytes)?;
        }
    } // CloseClipboard() commits synthesized formats (CF_LOCALE/CF_TEXT/CF_OEMTEXT or CF_DIB/CF_BITMAP) and finalizes the sequence number.
    after_close();
    let _clipboard = Clipboard::open_for(owner_hwnd)?;
    unsafe {
        if GetClipboardOwner() != owner_hwnd {
            return Err("clipboard ownership changed".into());
        }
        let receipt = Receipt {
            revision: GetClipboardSequenceNumber() as u64,
            token,
            format: format_name,
            digest: payload_digest,
            size,
        };
        // If an external writer replaced our offer after CloseClipboard(), it lacks
        // our unique marker and payload digest and must never be claimed as ours.
        if !inspect_open(&receipt) {
            return Err("clipboard ownership changed".into());
        }
        Ok(receipt)
    }
}
pub(super) fn write_text(text: &str, expected: Option<u64>) -> Result<Receipt, String> {
    write(13, text.encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect(), expected)
}
pub(super) fn write_image(_: &Path, bytes: Vec<u8>) -> Result<Receipt, String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default(); limits.max_alloc = Some(openless_core::dictation_references::MAX_SESSION_BYTES); reader.limits(limits);
    let image = reader.decode().map_err(|e| e.to_string())?.to_rgba8();
    let (width, height) = image.dimensions();
    let mut dib = vec![0u8; 124];
    dib[..4].copy_from_slice(&124u32.to_le_bytes()); dib[4..8].copy_from_slice(&(width as i32).to_le_bytes());
    dib[8..12].copy_from_slice(&(-(height as i32)).to_le_bytes()); dib[12..14].copy_from_slice(&1u16.to_le_bytes());
    dib[14..16].copy_from_slice(&32u16.to_le_bytes()); dib[16..20].copy_from_slice(&3u32.to_le_bytes());
    for (at, mask) in [(40, 0x00ff0000u32), (44, 0x0000ff00), (48, 0x000000ff), (52, 0xff000000)] { dib[at..at+4].copy_from_slice(&mask.to_le_bytes()); }
    dib[56..60].copy_from_slice(&0x73524742u32.to_le_bytes()); // LCS_sRGB.
    for pixel in image.pixels() { dib.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]); }
    write(17, dib, None)
}
pub(super) fn owns(receipt: &Receipt) -> bool {
    let Ok(_clipboard) = Clipboard::open() else { return false; };
    unsafe { inspect_open(receipt) }
}
pub(super) fn is_own_offer() -> bool {
    let Ok(_clipboard) = Clipboard::open() else { return false; };
    unsafe {
        let marker_fmt = format(MARKER);
        if marker_fmt == 0 {
            return false;
        }
        let memory = GetClipboardData(marker_fmt);
        if memory.is_null() {
            return false;
        }
        let size = GlobalSize(memory);
        if size > 4096 {
            return false;
        }
        let data = GlobalLock(memory);
        if data.is_null() {
            return false;
        }
        let bytes = std::slice::from_raw_parts(data, size);
        let end = bytes.iter().position(|b| *b == 0).unwrap_or(size);
        let token = String::from_utf8(bytes[..end].to_vec()).ok();
        GlobalUnlock(memory);
        token
            .and_then(|token| from_marker(token, GetClipboardSequenceNumber() as u64))
            .is_some_and(|receipt| inspect_open(&receipt))
    }
}

#[cfg(test)]
mod receipt_tests {
    use super::*;
    use image::ImageEncoder;

    fn utf16_bytes(text: &str) -> Vec<u8> {
        text.encode_utf16()
            .chain(Some(0))
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    fn external_copy(text: &str) {
        let _clipboard = Clipboard::open().unwrap();
        let bytes = utf16_bytes(text);
        unsafe {
            assert_ne!(EmptyClipboard(), 0);
            put(13, &bytes).unwrap();
        }
    }

    fn external_republish_preserving_marker(text: &str) -> Owner {
        let other = create_message_window().unwrap();
        {
            let _clipboard = Clipboard::open_for(other.0).unwrap();
            unsafe {
                let marker_fmt = format(MARKER);
                assert_ne!(marker_fmt, 0);
                let memory = GetClipboardData(marker_fmt);
                assert!(!memory.is_null());
                let size = GlobalSize(memory);
                assert!((1..=4096).contains(&size));
                let data = GlobalLock(memory);
                assert!(!data.is_null());
                let marker_bytes = std::slice::from_raw_parts(data, size).to_vec();
                GlobalUnlock(memory);

                assert_ne!(EmptyClipboard(), 0);
                put(13, &utf16_bytes(text)).unwrap();
                put(marker_fmt, &marker_bytes).unwrap();
            }
        }
        other
    }

    #[test]
    fn windows_receipt_matches_post_close_sequence_and_rejects_external_overwrite() {
        let receipt = write_text("application A", None).unwrap();
        let seq_after_write = unsafe { GetClipboardSequenceNumber() as u64 };
        assert_eq!(receipt.revision, seq_after_write);
        assert!(owns(&receipt));
        assert!(is_own_offer());
        assert_eq!(unsafe { GetClipboardSequenceNumber() as u64 }, seq_after_write);

        let next_receipt = write_text("application B", Some(receipt.revision)).unwrap();
        assert_ne!(next_receipt.revision, receipt.revision);
        assert_eq!(
            next_receipt.revision,
            unsafe { GetClipboardSequenceNumber() as u64 }
        );
        assert!(!owns(&receipt));
        assert!(owns(&next_receipt));
        assert!(write_text("stale", Some(receipt.revision)).is_err());

        // Identical text from an external owner lacks our marker and must not be owned.
        external_copy("application B");
        assert!(!owns(&next_receipt));
        assert!(!is_own_offer());

        // An external writer racing between CloseClipboard() and receipt sampling must never be claimed.
        let raced = write_after(13, utf16_bytes("application A"), None, || {
            external_copy("external B");
        });
        assert!(raced.is_err(), "external B must not acquire a receipt for A's write");
        assert!(!is_own_offer());

        // Even if a different window republishes the exact same text AND preserves our marker
        // between CloseClipboard() and reopen, GetClipboardOwner() mismatch must reject it.
        let mut other_owner = None;
        let raced_preserving_marker = write_after(13, utf16_bytes("application A"), None, || {
            other_owner = Some(external_republish_preserving_marker("application A"));
        });
        assert_eq!(
            raced_preserving_marker.err().as_deref(),
            Some("clipboard ownership changed"),
            "different window republishing with preserved marker must not be claimed"
        );
        drop(other_owner);

        let mut png_bytes = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png_bytes)
            .write_image(&[10, 20, 30, 255], 1, 1, image::ExtendedColorType::Rgba8)
            .unwrap();
        let img_receipt = write_image(Path::new("pixel.png"), png_bytes).unwrap();
        assert_eq!(
            img_receipt.revision,
            unsafe { GetClipboardSequenceNumber() as u64 }
        );
        assert!(owns(&img_receipt));
        assert!(is_own_offer());
    }
}
