unsafe extern "C" {
    fn ol_history_preview(data: *const u8, size: usize, out: *mut u8, capacity: usize) -> usize;
}

/// For the storage worker only. Input is a verified, local history attachment.
/// The native decoder receives no file URL and retains no reference to the input.
pub fn history_heic_preview(source: &[u8]) -> Option<Vec<u8>> {
    if source.len() > 16 * 1024 * 1024 || source.get(4..8) != Some(b"ftyp") {
        return None;
    }
    let mut png = vec![0u8; 4 * 1024 * 1024];
    // SAFETY: ImageIO reads the borrowed input synchronously, the bridge
    // checks output length against capacity before copying into this buffer.
    let size =
        unsafe { ol_history_preview(source.as_ptr(), source.len(), png.as_mut_ptr(), png.len()) };
    if size == 0 || size > png.len() {
        return None;
    }
    png.truncate(size);
    Some(png)
}
