use super::{Content, MAX_BYTES, windows_formats};
use std::ffi::c_void;
type Handle = *mut c_void;
#[link(name = "user32")]
extern "system" {
    fn OpenClipboard(window: Handle) -> i32;
    fn CloseClipboard() -> i32;
    fn IsClipboardFormatAvailable(format: u32) -> i32;
    fn GetClipboardData(format: u32) -> Handle;
    fn RegisterClipboardFormatW(name: *const u16) -> u32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GlobalLock(memory: Handle) -> *mut u8;
    fn GlobalUnlock(memory: Handle) -> i32;
    fn GlobalSize(memory: Handle) -> usize;
    fn MultiByteToWideChar(page: u32, flags: u32, input: *const u8, len: i32, output: *mut u16, capacity: i32) -> i32;
}
struct Clipboard;
impl Drop for Clipboard { fn drop(&mut self) { unsafe { CloseClipboard(); } } }
unsafe fn bytes(format: u32) -> Result<Vec<u8>, &'static str> {
    let handle = GetClipboardData(format);
    if handle.is_null() { return Err("captureFailed"); }
    let size = GlobalSize(handle);
    if size as u64 > MAX_BYTES { return Err("tooLarge"); }
    if size == 0 { return Err("captureFailed"); }
    let data = GlobalLock(handle);
    if data.is_null() { return Err("captureFailed"); }
    let copied = std::slice::from_raw_parts(data.cast_const(), size).to_vec();
    GlobalUnlock(handle);
    Ok(copied)
}
fn wide_hdrop(mut bytes: Vec<u8>) -> Result<Vec<u8>, &'static str> {
    if bytes.len() < 20 { return Err("captureFailed"); }
    if u32::from_le_bytes(bytes[16..20].try_into().unwrap()) != 0 { return Ok(bytes); }
    let offset = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
    if offset < 20 || offset >= bytes.len() { return Err("captureFailed"); }
    let raw = &bytes[offset..];
    let count = unsafe { MultiByteToWideChar(0, 0, raw.as_ptr(), raw.len() as i32, std::ptr::null_mut(), 0) };
    if count <= 0 { return Err("captureFailed"); }
    if count as u64 * 2 + 20 > MAX_BYTES { return Err("tooLarge"); }
    let mut wide = vec![0u16; count as usize];
    if unsafe { MultiByteToWideChar(0, 0, raw.as_ptr(), raw.len() as i32, wide.as_mut_ptr(), count) } != count { return Err("captureFailed"); }
    bytes.truncate(20); bytes[..4].copy_from_slice(&20u32.to_le_bytes()); bytes[16..20].copy_from_slice(&1u32.to_le_bytes());
    bytes.extend(wide.into_iter().flat_map(u16::to_le_bytes));
    Ok(bytes)
}
pub(super) fn read() -> Result<Option<Content>, &'static str> {
    let png_name: Vec<u16> = "PNG\0".encode_utf16().collect();
    let png = unsafe { RegisterClipboardFormatW(png_name.as_ptr()) };
    let mut opened = false;
    for attempt in 0..3 {
        if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 { opened = true; break; }
        if attempt < 2 { std::thread::sleep(std::time::Duration::from_millis(10)); }
    }
    if !opened { return Err("captureFailed"); }
    let guard = Clipboard;
    let format = [15, png, 17, 8, 13].into_iter().find(|f| *f != 0 && unsafe { IsClipboardFormatAvailable(*f) } != 0);
    let Some(format) = format else { return Ok(None); };
    let data = unsafe { bytes(format) };
    drop(guard);
    let data = data?;
    Ok(Some(match format {
        15 => Content::Files(windows_formats::hdrop(&wide_hdrop(data)?)?),
        17 | 8 => Content::Image(windows_formats::dib_to_png(&data)?, "png"),
        13 => Content::Text(windows_formats::unicode_text(&data)?),
        _ => {
            if !data.starts_with(b"\x89PNG\r\n\x1a\n") { return Err("captureFailed"); }
            Content::Image(data, "png")
        }
    }))
}

/// Validates the resolved `references_dir` copy root: creates it (and any
/// missing ancestor) as real, non-reparse-point directories, marks the copy
/// root hidden, and returns it unchanged.
pub(super) fn copy_root(references_dir: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    use std::os::windows::{ffi::OsStrExt, fs::MetadataExt};
    use std::{fs, io, path::Component};
    #[link(name = "kernel32")]
    extern "system" {
        fn SetFileAttributesW(path: *const u16, attributes: u32) -> i32;
    }
    if !references_dir.is_absolute()
        || references_dir
            .components()
            .any(|c| c == Component::ParentDir)
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    for path in references_dir
        .ancestors()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        // Never CreateDirectory on a drive root (`C:\` has no parent): Win32
        // answers ERROR_ACCESS_DENIED (5) rather than ALREADY_EXISTS there.
        if path.parent().is_some() {
            match fs::create_dir(path) {
                Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
                _ => {}
            }
        }
        let meta = fs::symlink_metadata(path)?;
        if !meta.is_dir() || meta.file_attributes() & 0x400 != 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    let meta = fs::symlink_metadata(references_dir)?;
    if meta.file_attributes() & 2 == 0 {
        let wide: Vec<_> = references_dir
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect();
        if unsafe { SetFileAttributesW(wide.as_ptr(), meta.file_attributes() | 2) } == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(references_dir.to_path_buf())
}

#[test]
fn references_windows_hidden_parent_and_uri_round_trip() {
    use openless_core::dictation_references::{Collector, ReferenceStore, render};
    use std::os::windows::fs::MetadataExt;
    crate::filesystem::install();
    let local = std::env::temp_dir().join(format!("引用 # {}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&local).unwrap();
    let references = local.join("data").join("Cache").join("References");
    let root = copy_root(&references).unwrap();
    assert_eq!(root, references);
    assert_ne!(root.metadata().unwrap().file_attributes() & 2, 0);
    assert!(references.is_dir());
    let store = ReferenceStore::for_process(root.clone()).unwrap();
    let mut collector = Collector::default();
    let png = windows_formats::dib_to_png(&windows_formats::tests::dib24()).unwrap();
    assert_eq!(
        collector.capture(&root, 10, Content::Image(png.clone(), "png")),
        None
    );
    let uri = render(&collector.references[0]);
    let file = url::Url::parse(&uri).unwrap().to_file_path().unwrap();
    assert_eq!(file, collector.references[0].path);
    assert_ne!(file.metadata().unwrap().file_attributes() & 2, 0);
    assert_eq!(std::fs::read(file).unwrap(), png);
    drop(store);
    std::fs::remove_dir_all(local).unwrap();
}
