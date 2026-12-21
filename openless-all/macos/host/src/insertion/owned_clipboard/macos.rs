use super::*;
use objc2::{
    msg_send,
    rc::autoreleasepool,
    runtime::{AnyClass, AnyObject, Bool},
};
use objc2_foundation::NSString;
#[link(name = "AppKit", kind = "framework")]
extern "C" {}
#[cfg(not(test))]
unsafe fn board() -> Option<*mut AnyObject> {
    let board: *mut AnyObject = msg_send![AnyClass::get("NSPasteboard")?, generalPasteboard];
    (!board.is_null()).then_some(board)
}
// Native receipt tests exercise AppKit on a private board. They must never
// replace the user's general pasteboard, even if an assertion unwinds.
#[cfg(test)]
unsafe fn board() -> Option<*mut AnyObject> {
    struct TestBoard(*mut AnyObject);
    impl Drop for TestBoard {
        fn drop(&mut self) {
            autoreleasepool(|_| unsafe {
                let _: () = msg_send![self.0, releaseGlobally];
                let _: () = msg_send![self.0, release];
            });
        }
    }
    thread_local! {
        static BOARD: Option<TestBoard> = autoreleasepool(|_| unsafe {
            let board: *mut AnyObject =
                msg_send![AnyClass::get("NSPasteboard")?, pasteboardWithUniqueName];
            if board.is_null() { return None; }
            let retained: *mut AnyObject = msg_send![board, retain];
            Some(TestBoard(retained))
        });
    }
    BOARD.with(|board| board.as_ref().map(|owned| owned.0))
}

unsafe fn marker_token(board: *mut AnyObject) -> Option<String> {
    let data: *mut AnyObject = msg_send![board, dataForType: &*NSString::from_str(MARKER)];
    if data.is_null() {
        return None;
    }
    let length: usize = msg_send![data, length];
    if length > 4096 {
        return None;
    }
    let token: *mut NSString = msg_send![board, stringForType: &*NSString::from_str(MARKER)];
    (!token.is_null()).then(|| (&*token).to_string())
}
unsafe fn inspect(board: *mut AnyObject, receipt: &Receipt) -> bool {
    let before: isize = msg_send![board, changeCount];
    if before < 0 || before as u64 != receipt.revision {
        return false;
    }
    if marker_token(board).as_deref() != Some(receipt.token.as_str()) {
        return false;
    }
    let value: *mut AnyObject =
        msg_send![board, dataForType: &*NSString::from_str(&receipt.format)];
    if value.is_null() {
        return false;
    }
    let size: usize = msg_send![value, length];
    let bytes: *const std::ffi::c_void = msg_send![value, bytes];
    if size != receipt.size || bytes.is_null() && size != 0 {
        return false;
    }
    let payload = if size == 0 {
        &[][..]
    } else {
        std::slice::from_raw_parts(bytes.cast::<u8>(), size)
    };
    let matches = digest(payload) == receipt.digest;
    let after: isize = msg_send![board, changeCount];
    matches && before == after
}
fn write(format: &str, bytes: &[u8], expected: Option<u64>) -> Result<Receipt, String> {
    write_after(format, bytes, expected, || {})
}
fn write_after(
    format: &str,
    bytes: &[u8],
    expected: Option<u64>,
    after_native_write: impl FnOnce(),
) -> Result<Receipt, String> {
    autoreleasepool(|_| unsafe {
        let board = board().ok_or("pasteboard unavailable")?;
        let token = marker(format, bytes);
        let item: *mut AnyObject = msg_send![
            AnyClass::get("NSPasteboardItem").ok_or("pasteboard item unavailable")?,
            new
        ];
        if item.is_null() {
            return Err("pasteboard item unavailable".into());
        }
        let result = (|| {
            let data: *mut AnyObject = msg_send![AnyClass::get("NSData").ok_or("data unavailable")?, dataWithBytes: bytes.as_ptr().cast::<std::ffi::c_void>(), length: bytes.len()];
            let value_ok: Bool =
                msg_send![item, setData: data, forType: &*NSString::from_str(format)];
            let marker_ok: Bool = msg_send![item, setString: &*NSString::from_str(&token), forType: &*NSString::from_str(MARKER)];
            if !value_ok.as_bool() {
                return Err("clipboard payload type preparation failed".into());
            }
            if !marker_ok.as_bool() {
                return Err("clipboard ownership marker preparation failed".into());
            }
            let objects: *mut AnyObject = msg_send![AnyClass::get("NSArray").ok_or("array unavailable")?, arrayWithObject: item];
            let before: isize = msg_send![board, changeCount];
            if expected.is_some_and(|revision| before < 0 || revision != before as u64) {
                return Err("clipboard ownership changed".into());
            }
            let _: isize = msg_send![board, clearContents];
            let written: Bool = msg_send![board, writeObjects: objects];
            if !written.as_bool() {
                return Err("clipboard write failed".into());
            }
            after_native_write();
            let revision: isize = msg_send![board, changeCount];
            if revision < 0 {
                return Err("clipboard revision unavailable".into());
            }
            let receipt = Receipt {
                revision: revision as u64,
                token,
                format: format.into(),
                digest: digest(bytes),
                size: bytes.len(),
            };
            if !inspect(board, &receipt) {
                return Err("clipboard ownership changed".into());
            }
            Ok(receipt)
        })();
        let _: () = msg_send![item, release];
        result
    })
}
pub(super) fn write_text(text: &str, expected: Option<u64>) -> Result<Receipt, String> {
    write("public.utf8-plain-text", text.as_bytes(), expected)
}
pub(super) fn write_image(path: &Path, bytes: Vec<u8>) -> Result<Receipt, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    write(
        match ext.as_str() {
            "tif" | "tiff" => "public.tiff",
            "jpg" | "jpeg" => "public.jpeg",
            _ => "public.png",
        },
        &bytes,
        None,
    )
}
pub(super) fn owns(receipt: &Receipt) -> bool {
    autoreleasepool(|_| unsafe { board().is_some_and(|b| inspect(b, receipt)) })
}
pub(super) fn is_own_offer() -> bool {
    autoreleasepool(|_| unsafe {
        let Some(board) = board() else {
            return false;
        };
        let revision: isize = msg_send![board, changeCount];
        if revision < 0 {
            return false;
        }
        marker_token(board)
            .and_then(|token| from_marker(token, revision as u64))
            .is_some_and(|receipt| inspect(board, &receipt))
    })
}

#[cfg(test)]
mod receipt_tests {
    use super::*;
    fn external_copy(text: &str) {
        autoreleasepool(|_| unsafe {
            let board = board().unwrap();
            let _: isize = msg_send![board, clearContents];
            let written: Bool = msg_send![board, setString: &*NSString::from_str(text), forType: &*NSString::from_str("public.utf8-plain-text")];
            assert!(written.as_bool());
        });
    }
    #[test]
    fn references_native_receipt_never_claims_external_b_in_the_write_to_receipt_window() {
        let result = write_after("public.utf8-plain-text", b"application A", None, || {
            external_copy("external B")
        });
        assert!(
            result.is_err(),
            "B must not acquire a receipt for A's write"
        );
        assert!(!is_own_offer());
        let receipt = write_text("application A", None).unwrap();
        assert!(owns(&receipt));
        external_copy("application A");
        assert!(!owns(&receipt));
        assert!(!is_own_offer());
    }
}
