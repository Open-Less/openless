use openless_core::text_delivery::lease::{
    ClipboardError, ClipboardItem, ClipboardSnapshot, OwnedRevisionLedger, WriteIntent,
    WriteOutcome, WriteReceipt, MAX_BACKUP_BYTES,
};
use std::{ffi::c_void, path::Path, sync::OnceLock};

type Handle = *mut c_void;

const CF_TEXT: u32 = 1;
const CF_OEMTEXT: u32 = 7;
const CF_UNICODETEXT: u32 = 13;
const CF_LOCALE: u32 = 16;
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

const HISTORY_EXCLUSIONS: [&str; 3] = [
    "ExcludeClipboardContentFromMonitorProcessing",
    "CanIncludeInClipboardHistory",
    "CanUploadToCloudClipboard",
];

fn history_exclusion_formats() -> &'static [u32; 3] {
    static FORMATS: OnceLock<[u32; 3]> = OnceLock::new();
    FORMATS.get_or_init(|| HISTORY_EXCLUSIONS.map(|name| unsafe { register_format(name) }))
}

// Win32 Clipboard Formats: the monitor marker excludes every representation.
// Local history uses a DWORD. Cloud synchronization is independent.
fn permits_local_capture(
    [monitor, history, _]: [u32; 3],
    available: impl Fn(u32) -> bool,
    read_dword: impl FnOnce(u32) -> Option<u32>,
) -> bool {
    monitor != 0
        && history != 0
        && !available(monitor)
        && (!available(history) || read_dword(history) == Some(1))
}

pub(crate) enum OpenOffer {
    Owned,
    External,
    Protected,
}

// Keep the clipboard open from the revision check through the payload read.
pub(crate) fn classify_open_offer() -> OpenOffer {
    let Some(rev) = sequence() else {
        return OpenOffer::Protected;
    };
    if LEDGER.contains(0, rev) {
        return OpenOffer::Owned;
    }
    if permits_local_capture(
        *history_exclusion_formats(),
        |format| unsafe { IsClipboardFormatAvailable(format) != 0 },
        |format| unsafe {
            let handle = GetClipboardData(format);
            if handle.is_null() || GlobalSize(handle) < size_of::<u32>() {
                return None;
            }
            let locked = GlobalLockGuard::lock(handle).ok()?;
            Some(locked.ptr.cast::<u32>().read_unaligned())
        },
    ) {
        OpenOffer::External
    } else {
        OpenOffer::Protected
    }
}

// Unknown formats can carry application state or protected content.
// A Unicode string cannot restore an accompanying RTF or HTML offer.
fn is_non_text_format(format_id: u32) -> bool {
    !matches!(format_id, CF_TEXT | CF_OEMTEXT | CF_UNICODETEXT | CF_LOCALE)
}

fn decode_utf16le_clipboard(bytes: &[u8]) -> Result<String, ClipboardError> {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|&unit| unit != 0)
        .collect();
    String::from_utf16(&units)
        .map_err(|_| ClipboardError::Unavailable("clipboard UTF-16 text is invalid".into()))
}

struct ClipboardData(Handle);

impl ClipboardData {
    fn prepare(bytes: &[u8]) -> Result<Self, ClipboardError> {
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE_ZEROINIT, bytes.len().max(1));
            if memory.is_null() {
                return Err(ClipboardError::WriteFailed(
                    "clipboard allocation failed".into(),
                ));
            }
            let data = Self(memory);
            let target = GlobalLock(memory);
            if target.is_null() {
                return Err(ClipboardError::WriteFailed("clipboard lock failed".into()));
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
            GlobalUnlock(memory);
            Ok(data)
        }
    }

    fn publish(mut self, format: u32) -> Result<(), ClipboardError> {
        if unsafe { SetClipboardData(format, self.0) }.is_null() {
            return Err(ClipboardError::WriteFailed("clipboard write failed".into()));
        }
        // A successful SetClipboardData transfers the HGLOBAL to Windows.
        self.0 = std::ptr::null_mut();
        Ok(())
    }
}

impl Drop for ClipboardData {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                GlobalFree(self.0);
            }
        }
    }
}

fn unicode_bytes(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain(Some(0))
        .flat_map(u16::to_le_bytes)
        .collect()
}

// The same registered names on an external offer can signal sensitive data.
// Only our own writes are known to contain zero DWORD exclusions.
#[derive(Default)]
struct TextOffer {
    has_text: bool,
    hints: Vec<usize>,
}

impl TextOffer {
    fn include(&mut self, format: u32, own_hints: Option<&[u32; 3]>) -> bool {
        if is_non_text_format(format) {
            let Some(index) = own_hints.and_then(|ids| ids.iter().position(|&id| id == format))
            else {
                return false;
            };
            self.hints.push(index);
        } else if format != CF_LOCALE {
            self.has_text = true;
        }
        true
    }

    fn snapshot(self, text: String) -> ClipboardSnapshot {
        if self.hints.is_empty() {
            return ClipboardSnapshot::Text(text);
        }
        let mut formats = Vec::with_capacity(self.hints.len() + 1);
        for index in self.hints {
            formats.push((
                HISTORY_EXCLUSIONS[index].into(),
                0u32.to_le_bytes().to_vec(),
            ));
        }
        formats.push(("CF_UNICODETEXT".into(), unicode_bytes(&text)));
        ClipboardSnapshot::Items(vec![ClipboardItem(formats)].into())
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

        let mut offer = TextOffer::default();
        let own_hints = LEDGER
            .contains(0, seq as u64)
            .then(history_exclusion_formats);
        while fmt != 0 {
            if !offer.include(fmt, own_hints) {
                return Ok((ClipboardSnapshot::NonText, seq as u64));
            }
            SetLastError(0);
            fmt = EnumClipboardFormats(fmt);
            if fmt == 0 && GetLastError() != 0 {
                return Err(ClipboardError::Unavailable(
                    "clipboard format enumeration failed".into(),
                ));
            }
        }

        if !offer.has_text {
            return Ok((ClipboardSnapshot::NonText, seq as u64));
        }

        match read_unicode_text_open() {
            Ok(text) => Ok((offer.snapshot(text), seq as u64)),
            Err(ClipboardError::TooLarge) => Ok((ClipboardSnapshot::NonText, seq as u64)),
            Err(error) => Err(error),
        }
    }
}

pub(crate) fn read_text() -> Result<Option<String>, ClipboardError> {
    let _clipboard = Clipboard::open()?;
    if matches!(classify_open_offer(), OpenOffer::Protected) {
        return Err(ClipboardError::Protected);
    }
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
    hints: &[u32],
) -> Result<WriteOutcome, ClipboardError> {
    let data = ClipboardData::prepare(bytes)?;
    let mut prepared = Vec::with_capacity(hints.len());
    for &id in hints {
        if id == 0 {
            return Err(ClipboardError::WriteFailed(
                "clipboard history format unavailable".into(),
            ));
        }
        prepared.push((id, ClipboardData::prepare(&0u32.to_le_bytes())?));
    }
    let (owner, accepted) = {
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
        }
        // Install the exclusions before publishing any sensitive payload.
        let accepted = prepared
            .into_iter()
            .try_for_each(|(id, hint)| hint.publish(id))
            .and_then(|()| data.publish(format_id));
        if accepted.is_err() && !hints.is_empty() {
            // Rollback expects an empty board even when just the metadata was published.
            unsafe {
                EmptyClipboard();
            }
        }
        (clipboard.owner, accepted)
    };
    // CloseClipboard() has completed synchronously; Windows has finished format synthesis.
    // Verify ownership and record the post-synthesis sequence number without reopening.
    let revision = verify_post_close_ownership(owner)?;
    let receipt = WriteReceipt {
        revision,
        board_id: 0,
    };
    LEDGER.record(receipt);
    accepted.map_err(|_| ClipboardError::ClearedBeforeFailure(receipt))?;
    Ok(WriteOutcome::Written(receipt))
}

pub(crate) fn write_text(
    text: &str,
    expected: Option<u64>,
    intent: WriteIntent,
) -> Result<WriteOutcome, ClipboardError> {
    let hints: &[u32] = if intent == WriteIntent::Transient {
        history_exclusion_formats()
    } else {
        &[]
    };
    write_raw(CF_UNICODETEXT, &unicode_bytes(text), expected, hints)
}

pub(crate) fn restore_items(
    items: &[ClipboardItem],
    expected: u64,
) -> Result<WriteOutcome, ClipboardError> {
    let invalid = || ClipboardError::WriteFailed("unsupported clipboard snapshot".into());
    let [ClipboardItem(formats)] = items else {
        return Err(invalid());
    };
    let ((name, bytes), metadata) = formats.split_last().ok_or_else(invalid)?;
    if name != "CF_UNICODETEXT" || bytes.len() > MAX_BACKUP_BYTES || metadata.is_empty() {
        return Err(invalid());
    }
    let mut hints = Vec::new();
    for (name, value) in metadata {
        let index = HISTORY_EXCLUSIONS
            .iter()
            .position(|&known| known == name)
            .ok_or_else(invalid)?;
        let id = history_exclusion_formats()[index];
        if value != &0u32.to_le_bytes() || hints.contains(&id) {
            return Err(invalid());
        }
        hints.push(id);
    }
    write_raw(CF_UNICODETEXT, bytes, Some(expected), &hints)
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
    write_raw(CF_DIBV5, &dib, expected, history_exclusion_formats())
}

pub(crate) fn owns(receipt: &WriteReceipt) -> bool {
    LEDGER.owns(receipt, 0, sequence())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_capture_respects_monitor_and_history_before_reading_payloads() {
        let formats = [0xc001, 0xc002, 0xc003];
        let [monitor, history, cloud] = formats;
        let without_read = |offers: &[u32]| {
            permits_local_capture(
                formats,
                |id| offers.contains(&id),
                |_| panic!("unexpected read"),
            )
        };
        assert!(without_read(&[CF_UNICODETEXT]));
        assert!(without_read(&[15, cloud]));
        assert!(!without_read(&[CF_DIBV5, monitor, history]));
        for value in [None, Some(0), Some(1), Some(2)] {
            let allowed = permits_local_capture(
                formats,
                |id| id == history,
                |id| {
                    assert_eq!(id, history);
                    value
                },
            );
            assert_eq!(allowed, value == Some(1));
        }
    }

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
    fn only_owned_text_can_restore_the_registered_exclusions() {
        let exclusions = [0xc001, 0xc002, 0xc003];
        let snapshot = |owned: bool, extra: &[u32]| {
            let mut offer = TextOffer::default();
            let hints = owned.then_some(&exclusions);
            for &id in extra
                .iter()
                .chain(&[CF_UNICODETEXT, CF_OEMTEXT, CF_TEXT, CF_LOCALE])
            {
                if !offer.include(id, hints) {
                    return ClipboardSnapshot::NonText;
                }
            }
            offer.snapshot("a\r\n🙂".into())
        };
        for owned in [false, true] {
            assert_eq!(
                snapshot(owned, &[]),
                ClipboardSnapshot::Text("a\r\n🙂".into())
            );
            for other in [0xc004, 0xc005, CF_DIBV5, 15] {
                assert_eq!(
                    snapshot(owned, &[exclusions[0], other]),
                    ClipboardSnapshot::NonText
                );
            }
        }
        assert_eq!(snapshot(false, &exclusions), ClipboardSnapshot::NonText);
        for count in 1..=3 {
            let ClipboardSnapshot::Items(items) = snapshot(true, &exclusions[..count]) else {
                panic!("the previous manual copy must be restorable");
            };
            assert_eq!(items.len(), 1);
            let formats = &items[0].0;
            assert_eq!(formats.len(), count + 1);
            for (index, (name, bytes)) in formats[..count].iter().enumerate() {
                assert_eq!(name, HISTORY_EXCLUSIONS[index]);
                assert_eq!(bytes, &[0, 0, 0, 0]);
            }
            assert_eq!(formats[count].0, "CF_UNICODETEXT");
            assert_eq!(
                decode_utf16le_clipboard(&formats[count].1).unwrap(),
                "a\r\n🙂"
            );
        }
    }

    #[test]
    fn non_text_classifier_protects_images_and_files_while_allowing_text_formats() {
        const CF_BITMAP: u32 = 2;
        const CF_DIB: u32 = 8;
        const CF_HDROP: u32 = 15;
        assert!(is_non_text_format(CF_HDROP));
        assert!(is_non_text_format(CF_DIB));
        assert!(is_non_text_format(CF_DIBV5));
        assert!(is_non_text_format(CF_BITMAP));
        assert!(is_non_text_format(49152));
        assert!(is_non_text_format(49153));
        assert!(is_non_text_format(65534));
        assert!(!is_non_text_format(CF_OEMTEXT));
        assert!(!is_non_text_format(CF_UNICODETEXT));
        assert!(!is_non_text_format(CF_TEXT));
        assert!(!is_non_text_format(16)); // CF_LOCALE
    }
}
