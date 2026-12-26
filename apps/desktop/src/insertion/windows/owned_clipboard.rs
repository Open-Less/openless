use openless_desktop_host::insertion::lease::{
    ClipboardError, ClipboardSnapshot, OwnedRevisionLedger, WriteIntent, WriteOutcome,
    WriteReceipt, MAX_BACKUP_BYTES,
};
use std::{ffi::c_void, path::Path, sync::OnceLock};

type Handle = *mut c_void;

const CF_TEXT: u32 = 1;
const CF_BITMAP: u32 = 2;
const CF_METAFILEPICT: u32 = 3;
const CF_OEMTEXT: u32 = 7;
const CF_DIB: u32 = 8;
const CF_PALETTE: u32 = 9;
const CF_UNICODETEXT: u32 = 13;
const CF_ENHMETAFILE: u32 = 14;
const CF_HDROP: u32 = 15;
const CF_DIBV5: u32 = 17;

const GMEM_MOVEABLE_ZEROINIT: u32 = 0x0042;
const HWND_MESSAGE: Handle = -3isize as Handle;

// Bounded progressive backoff (~130ms total) to ride out transient locks from
// Windows Clipboard History (cbdhsvc), RDP clipboard redirection, and managers.
const OPEN_RETRY_DELAYS_MS: [u64; 11] = [5, 5, 8, 10, 12, 15, 15, 15, 15, 15, 15];

static LEDGER: OwnedRevisionLedger = OwnedRevisionLedger::new();

#[link(name = "user32")]
extern "system" {
    fn OpenClipboard(window: Handle) -> i32;
    fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32;
    fn SetClipboardData(format: u32, data: Handle) -> Handle;
    fn GetClipboardData(format: u32) -> Handle;
    fn GetClipboardSequenceNumber() -> u32;
    fn GetClipboardOwner() -> Handle;
    fn EnumClipboardFormats(format: u32) -> u32;
    fn IsClipboardFormatAvailable(format: u32) -> i32;
    fn RegisterClipboardFormatW(name: *const u16) -> u32;
    fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Handle,
        menu: Handle,
        instance: Handle,
        param: Handle,
    ) -> Handle;
    fn DestroyWindow(window: Handle) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GlobalAlloc(flags: u32, bytes: usize) -> Handle;
    fn GlobalFree(memory: Handle) -> Handle;
    fn GlobalLock(memory: Handle) -> *mut u8;
    fn GlobalUnlock(memory: Handle) -> i32;
    fn GlobalSize(memory: Handle) -> usize;
    fn GetLastError() -> u32;
    fn SetLastError(code: u32);
}

struct Owner(Handle);
impl Drop for Owner {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0);
        }
    }
}

thread_local! {
    static OWNER: std::cell::RefCell<Option<Owner>> = const { std::cell::RefCell::new(None) };
}

fn owner() -> Result<Handle, ClipboardError> {
    if let Some(handle) = OWNER.with(|owner| owner.borrow().as_ref().map(|owner| owner.0)) {
        return Ok(handle);
    }
    let class = "STATIC\0".encode_utf16().collect::<Vec<_>>();
    let window = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            std::ptr::null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if window.is_null() {
        return Err(ClipboardError::Unavailable(
            "clipboard owner window unavailable".into(),
        ));
    }
    OWNER.with(|owner| {
        let mut slot = owner.borrow_mut();
        if let Some(existing) = slot.as_ref() {
            unsafe {
                DestroyWindow(window);
            }
            Ok(existing.0)
        } else {
            *slot = Some(Owner(window));
            Ok(window)
        }
    })
}

struct Clipboard {
    owner: Handle,
}

impl Clipboard {
    fn open() -> Result<Self, ClipboardError> {
        let owner = owner()?;
        if unsafe { OpenClipboard(owner) } != 0 {
            return Ok(Self { owner });
        }
        for delay_ms in OPEN_RETRY_DELAYS_MS {
            std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            if unsafe { OpenClipboard(owner) } != 0 {
                return Ok(Self { owner });
            }
        }
        Err(ClipboardError::Unavailable(
            "clipboard occupied by another process".into(),
        ))
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}

struct GlobalLockGuard {
    handle: Handle,
    ptr: *const u8,
}

impl GlobalLockGuard {
    unsafe fn lock(handle: Handle) -> Result<Self, ClipboardError> {
        let ptr = GlobalLock(handle);
        if ptr.is_null() {
            return Err(ClipboardError::Unavailable(
                "clipboard memory lock failed".into(),
            ));
        }
        Ok(Self { handle, ptr })
    }
}

impl Drop for GlobalLockGuard {
    fn drop(&mut self) {
        unsafe {
            GlobalUnlock(self.handle);
        }
    }
}

unsafe fn register_format(name: &str) -> u32 {
    let wide = name.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
    RegisterClipboardFormatW(wide.as_ptr())
}

struct HistoryExclusionFormats {
    exclude_monitor: u32,
    can_include_history: u32,
    can_upload_cloud: u32,
}

fn history_exclusion_formats() -> &'static HistoryExclusionFormats {
    static FORMATS: OnceLock<HistoryExclusionFormats> = OnceLock::new();
    FORMATS.get_or_init(|| unsafe {
        HistoryExclusionFormats {
            exclude_monitor: register_format("ExcludeClipboardContentFromMonitorProcessing"),
            can_include_history: register_format("CanIncludeInClipboardHistory"),
            can_upload_cloud: register_format("CanUploadToCloudClipboard"),
        }
    })
}

fn non_text_registered_formats() -> &'static [u32] {
    static FORMATS: OnceLock<Vec<u32>> = OnceLock::new();
    FORMATS.get_or_init(|| {
        const NAMES: &[&str] = &[
            "PNG",
            "JFIF",
            "GIF",
            "image/png",
            "image/jpeg",
            "image/webp",
            "FileGroupDescriptorW",
            "FileGroupDescriptor",
            "FileNameW",
            "FileName",
            "Shell IDList Array",
            "Preferred DropEffect",
        ];
        NAMES
            .iter()
            .filter_map(|name| {
                let id = unsafe { register_format(name) };
                (id != 0).then_some(id)
            })
            .collect()
    })
}

fn is_non_text_format(format_id: u32, registered_non_text: &[u32]) -> bool {
    matches!(
        format_id,
        CF_BITMAP | CF_METAFILEPICT | CF_DIB | CF_PALETTE | CF_ENHMETAFILE | CF_HDROP | CF_DIBV5
    ) || registered_non_text.contains(&format_id)
}

fn decode_utf16le_clipboard(bytes: &[u8]) -> Result<String, ClipboardError> {
    let units: Vec<u16> = bytes
        .as_chunks::<2>().0.iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|&unit| unit != 0)
        .collect();
    String::from_utf16(&units)
        .map_err(|_| ClipboardError::Unavailable("clipboard UTF-16 text is invalid".into()))
}

unsafe fn put(format: u32, bytes: &[u8]) -> Result<(), ClipboardError> {
    let memory = GlobalAlloc(GMEM_MOVEABLE_ZEROINIT, bytes.len().max(1));
    if memory.is_null() {
        return Err(ClipboardError::WriteFailed(
            "clipboard allocation failed".into(),
        ));
    }
    let data = GlobalLock(memory);
    if data.is_null() {
        GlobalFree(memory);
        return Err(ClipboardError::WriteFailed("clipboard lock failed".into()));
    }
    if !bytes.is_empty() {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
    }
    GlobalUnlock(memory);
    if SetClipboardData(format, memory).is_null() {
        GlobalFree(memory);
        return Err(ClipboardError::WriteFailed("clipboard write failed".into()));
    }
    Ok(())
}

unsafe fn apply_history_exclusion_hints() {
    let formats = history_exclusion_formats();
    let zero_dword = 0u32.to_le_bytes();
    for format_id in [
        formats.exclude_monitor,
        formats.can_include_history,
        formats.can_upload_cloud,
    ] {
        if format_id != 0 {
            let _ = put(format_id, &zero_dword);
        }
    }
}

unsafe fn read_unicode_text_open() -> Result<String, ClipboardError> {
    let handle = GetClipboardData(CF_UNICODETEXT);
    if handle.is_null() {
        return Err(ClipboardError::Unavailable(
            "clipboard text handle unavailable".into(),
        ));
    }
    let size = GlobalSize(handle);
    if size > MAX_BACKUP_BYTES {
        return Err(ClipboardError::TooLarge);
    }
    if size == 0 {
        return Ok(String::new());
    }
    let locked = GlobalLockGuard::lock(handle)?;
    let slice = std::slice::from_raw_parts(locked.ptr, size);
    decode_utf16le_clipboard(slice)
}

fn verify_post_close_ownership(owner: Handle) -> Result<u64, ClipboardError> {
    unsafe {
        let owner_before = GetClipboardOwner();
        let seq_before = GetClipboardSequenceNumber();
        let owner_after = GetClipboardOwner();
        let seq_after = GetClipboardSequenceNumber();
        if owner_before != owner || owner_after != owner {
            return Err(ClipboardError::OwnershipLost);
        }
        if seq_before == 0 || seq_before != seq_after {
            return Err(ClipboardError::OwnershipLost);
        }
        Ok(seq_after as u64)
    }
}

pub(crate) fn sequence() -> Option<u64> {
    let seq = unsafe { GetClipboardSequenceNumber() };
    (seq != 0).then_some(seq as u64)
}

pub(crate) fn snapshot() -> Result<(ClipboardSnapshot, u64), ClipboardError> {
    let _clipboard = Clipboard::open()?;
    unsafe {
        let seq = GetClipboardSequenceNumber();
        if seq == 0 {
            return Err(ClipboardError::Unavailable(
                "clipboard revision unavailable".into(),
            ));
        }
        SetLastError(0);
        let mut fmt = EnumClipboardFormats(0);
        if fmt == 0 {
            return if GetLastError() == 0 {
                Ok((ClipboardSnapshot::Empty, seq as u64))
            } else {
                Err(ClipboardError::Unavailable(
                    "clipboard format enumeration failed".into(),
                ))
            };
        }

        let registered_non_text = non_text_registered_formats();
        let mut has_text = false;
        let mut has_non_text = false;
        while fmt != 0 {
            if matches!(fmt, CF_TEXT | CF_OEMTEXT | CF_UNICODETEXT) {
                has_text = true;
            }
            if is_non_text_format(fmt, registered_non_text) {
                has_non_text = true;
            }
            SetLastError(0);
            fmt = EnumClipboardFormats(fmt);
            if fmt == 0 && GetLastError() != 0 {
                return Err(ClipboardError::Unavailable(
                    "clipboard format enumeration failed".into(),
                ));
            }
        }

        if has_non_text || !has_text {
            return Ok((ClipboardSnapshot::NonText, seq as u64));
        }

        match read_unicode_text_open() {
            Ok(text) => Ok((ClipboardSnapshot::Text(text), seq as u64)),
            Err(ClipboardError::TooLarge) => Ok((ClipboardSnapshot::NonText, seq as u64)),
            Err(error) => Err(error),
        }
    }
}

pub(crate) fn read_text() -> Result<Option<String>, ClipboardError> {
    let _clipboard = Clipboard::open()?;
    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
            return Ok(None);
        }
        read_unicode_text_open().map(Some)
    }
}

fn write_raw(
    format_id: u32,
    bytes: &[u8],
    expected: Option<u64>,
    intent: WriteIntent,
) -> Result<WriteOutcome, ClipboardError> {
    let owner = {
        let clipboard = Clipboard::open()?;
        unsafe {
            if let Some(exp) = expected {
                let current = GetClipboardSequenceNumber() as u64;
                if current == 0 || current != exp {
                    return Ok(WriteOutcome::CasMismatch);
                }
            }
            if EmptyClipboard() == 0 {
                return Err(ClipboardError::WriteFailed("clipboard clear failed".into()));
            }
            put(format_id, bytes)?;
            if matches!(intent, WriteIntent::Transient | WriteIntent::Restore) {
                apply_history_exclusion_hints();
            }
        }
        clipboard.owner
    };
    // CloseClipboard() has completed synchronously; Windows has finished format synthesis.
    // Verify ownership and record the post-synthesis sequence number without reopening.
    let revision = verify_post_close_ownership(owner)?;
    let receipt = WriteReceipt {
        revision,
        board_id: 0,
    };
    LEDGER.record(receipt);
    Ok(WriteOutcome::Written(receipt))
}

pub(crate) fn write_text(
    text: &str,
    expected: Option<u64>,
    intent: WriteIntent,
) -> Result<WriteOutcome, ClipboardError> {
    let bytes: Vec<u8> = text
        .encode_utf16()
        .chain(Some(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    write_raw(CF_UNICODETEXT, &bytes, expected, intent)
}

pub(crate) fn clear_if_revision(expected: u64) -> Result<WriteOutcome, ClipboardError> {
    let owner = {
        let clipboard = Clipboard::open()?;
        unsafe {
            let current = GetClipboardSequenceNumber() as u64;
            if current == 0 || current != expected {
                return Ok(WriteOutcome::CasMismatch);
            }
            if EmptyClipboard() == 0 {
                return Err(ClipboardError::WriteFailed("clipboard clear failed".into()));
            }
        }
        clipboard.owner
    };
    let revision = verify_post_close_ownership(owner)?;
    let receipt = WriteReceipt {
        revision,
        board_id: 0,
    };
    LEDGER.record(receipt);
    Ok(WriteOutcome::Written(receipt))
}

pub(crate) fn write_image(
    path: &Path,
    expected: Option<u64>,
) -> Result<WriteOutcome, ClipboardError> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| {
            file.take(openless_core::dictation_references::MAX_BYTES + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|error| ClipboardError::WriteFailed(error.to_string()))?;
    if bytes.len() as u64 > openless_core::dictation_references::MAX_BYTES {
        return Err(ClipboardError::TooLarge);
    }

    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| ClipboardError::WriteFailed(error.to_string()))?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(openless_core::dictation_references::MAX_SESSION_BYTES);
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|error| ClipboardError::WriteFailed(error.to_string()))?
        .to_rgba8();
    let (width, height) = image.dimensions();
    let mut dib = vec![0u8; 124];
    dib[..4].copy_from_slice(&124u32.to_le_bytes());
    dib[4..8].copy_from_slice(&(width as i32).to_le_bytes());
    dib[8..12].copy_from_slice(&(-(height as i32)).to_le_bytes());
    dib[12..14].copy_from_slice(&1u16.to_le_bytes());
    dib[14..16].copy_from_slice(&32u16.to_le_bytes());
    dib[16..20].copy_from_slice(&3u32.to_le_bytes());
    for (at, mask) in [
        (40, 0x00ff0000u32),
        (44, 0x0000ff00),
        (48, 0x000000ff),
        (52, 0xff000000),
    ] {
        dib[at..at + 4].copy_from_slice(&mask.to_le_bytes());
    }
    dib[56..60].copy_from_slice(&0x73524742u32.to_le_bytes());
    for pixel in image.pixels() {
        dib.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
    }
    write_raw(CF_DIBV5, &dib, expected, WriteIntent::Transient)
}

pub(crate) fn owns(receipt: &WriteReceipt) -> bool {
    LEDGER.owns(receipt, 0, sequence())
}

pub(crate) fn is_own_offer() -> bool {
    sequence().is_some_and(|rev| LEDGER.contains(0, rev))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16le_decoder_handles_padded_global_size_crlf_and_nul_termination() {
        let mut raw: Vec<u8> = "hello\r\n世界😀\0ignored"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        raw.push(0xAB); // Simulate odd trailing heap padding past NUL.
        assert_eq!(decode_utf16le_clipboard(&raw).unwrap(), "hello\r\n世界😀");
        assert_eq!(decode_utf16le_clipboard(&[0, 0]).unwrap(), "");
    }

    #[test]
    fn non_text_classifier_protects_images_and_files_while_allowing_text_formats() {
        let registered = [49152, 49153];
        assert!(is_non_text_format(CF_HDROP, &registered));
        assert!(is_non_text_format(CF_DIB, &registered));
        assert!(is_non_text_format(CF_DIBV5, &registered));
        assert!(is_non_text_format(CF_BITMAP, &registered));
        assert!(is_non_text_format(49152, &registered));
        assert!(!is_non_text_format(CF_UNICODETEXT, &registered));
        assert!(!is_non_text_format(CF_TEXT, &registered));
        assert!(!is_non_text_format(16, &registered)); // CF_LOCALE
    }
}
