//! Inspect every advertised type before asking any provider for a payload.
use super::{
    board, board_id, ClipboardError, ClipboardItem, ClipboardSnapshot, AUTO_GENERATED_TYPE_UTI,
    LEDGER, MAX_BACKUP_BYTES, MAX_ITEMS, MAX_TYPES_PER_ITEM, TRANSIENT_TYPE_UTI,
    UTF8_PLAIN_TEXT_UTI,
};
use objc2::{msg_send, rc::autoreleasepool, runtime::AnyObject};
use objc2_foundation::NSString;
use openless_core::dictation_references::{ClipboardContent, MAX_BYTES, MAX_REFERENCES};
use std::ffi::c_void;

struct Item {
    object: *mut AnyObject,
    types: Vec<String>,
}

impl Item {
    fn offers(&self, name: &str) -> bool {
        self.types.iter().any(|ty| ty == name)
    }

    // Item objects are valid only inside the autorelease pool of the same read.
    unsafe fn bytes(&self, name: &str, budget: &mut usize) -> Result<Vec<u8>, ClipboardError> {
        let data: *mut AnyObject = msg_send![self.object, dataForType: &*NSString::from_str(name)];
        if data.is_null() {
            return Err(ClipboardError::Unavailable(
                "missing pasteboard data".into(),
            ));
        }
        let len: usize = msg_send![data, length];
        *budget = budget.checked_sub(len).ok_or(ClipboardError::TooLarge)?;
        if len == 0 {
            return Ok(Vec::new());
        }
        let bytes: *const c_void = msg_send![data, bytes];
        if bytes.is_null() {
            return Err(ClipboardError::Unavailable(
                "missing pasteboard buffer".into(),
            ));
        }
        Ok(std::slice::from_raw_parts(bytes.cast::<u8>(), len).to_vec())
    }
}

fn restorable_type(uti: &str) -> bool {
    !uti.is_empty()
        && uti.len() <= 512
        && !uti.contains('\0')
        && !matches!(
            uti,
            "org.nspasteboard.ConcealedType" | "com.agilebits.onepassword"
        )
        && !uti.to_ascii_lowercase().contains("promise")
}

unsafe fn describe(pb: *mut AnyObject) -> Result<Vec<Item>, ClipboardError> {
    let items: *mut AnyObject = msg_send![pb, pasteboardItems];
    let count: usize = if items.is_null() {
        0
    } else {
        msg_send![items, count]
    };
    if count == 0 {
        let types: *mut AnyObject = msg_send![pb, types];
        if !types.is_null() {
            let n: usize = msg_send![types, count];
            if n == 0 {
                return Ok(Vec::new());
            }
        }
        return Err(ClipboardError::Protected);
    }
    if count > MAX_ITEMS {
        return Err(ClipboardError::TooLarge);
    }
    let mut metadata = Vec::with_capacity(count);
    for index in 0..count {
        let object: *mut AnyObject = msg_send![items, objectAtIndex: index];
        if object.is_null() {
            return Err(ClipboardError::Protected);
        }
        let types: *mut AnyObject = msg_send![object, types];
        if types.is_null() {
            return Err(ClipboardError::Protected);
        }
        let n: usize = msg_send![types, count];
        if !(1..=MAX_TYPES_PER_ITEM).contains(&n) {
            return Err(ClipboardError::Protected);
        }
        let mut names = Vec::with_capacity(n);
        for k in 0..n {
            let ty: *mut NSString = msg_send![types, objectAtIndex: k];
            if ty.is_null() {
                return Err(ClipboardError::Protected);
            }
            let name = (&*ty).to_string();
            if !restorable_type(&name) {
                return Err(ClipboardError::Protected);
            }
            names.push(name);
        }
        metadata.push(Item {
            object,
            types: names,
        });
    }
    Ok(metadata)
}

fn at_revision<T>(
    read: impl FnOnce(*mut AnyObject, u64) -> Result<T, ClipboardError>,
) -> Result<(T, u64), ClipboardError> {
    autoreleasepool(|_| unsafe {
        let pb =
            board().ok_or_else(|| ClipboardError::Unavailable("pasteboard unavailable".into()))?;
        let before: isize = msg_send![pb, changeCount];
        let revision = u64::try_from(before).map_err(|_| ClipboardError::OwnershipLost)?;
        let result = read(pb, revision);
        let after: isize = msg_send![pb, changeCount];
        if before != after {
            return Err(ClipboardError::OwnershipLost);
        }
        result.map(|value| (value, revision))
    })
}

unsafe fn snapshot_items(items: Vec<Item>) -> Result<ClipboardSnapshot, ClipboardError> {
    if items.is_empty() {
        return Ok(ClipboardSnapshot::Empty);
    }
    let mut budget = MAX_BACKUP_BYTES;
    let mut backup = Vec::with_capacity(items.len());
    for item in items {
        let mut formats = Vec::with_capacity(item.types.len());
        for name in &item.types {
            formats.push((name.clone(), item.bytes(name, &mut budget)?));
        }
        backup.push(ClipboardItem(formats));
    }
    if backup.len() == 1 && backup[0].0.len() == 1 && backup[0].0[0].0 == UTF8_PLAIN_TEXT_UTI {
        let (_, bytes) = backup.pop().unwrap().0.pop().unwrap();
        return String::from_utf8(bytes)
            .map(ClipboardSnapshot::Text)
            .map_err(|_| ClipboardError::Protected);
    }
    Ok(ClipboardSnapshot::Items(backup.into()))
}

pub(crate) fn snapshot() -> Result<(ClipboardSnapshot, u64), ClipboardError> {
    at_revision(|pb, _| unsafe {
        match describe(pb).and_then(|items| snapshot_items(items)) {
            Err(ClipboardError::Protected | ClipboardError::TooLarge) => {
                Ok(ClipboardSnapshot::NonText)
            }
            other => other,
        }
    })
}

unsafe fn plain_text(items: &[Item], mut budget: usize) -> Result<Option<String>, ClipboardError> {
    // AppKit joins text items with newlines. Read from the inspected items, never a newer board.
    let mut text: Option<String> = None;
    for item in items.iter().filter(|item| item.offers(UTF8_PLAIN_TEXT_UTI)) {
        if let Some(body) = &mut text {
            budget = budget.checked_sub(1).ok_or(ClipboardError::TooLarge)?;
            body.push('\n');
        }
        let bytes = item.bytes(UTF8_PLAIN_TEXT_UTI, &mut budget)?;
        let part = std::str::from_utf8(&bytes).map_err(|_| ClipboardError::Protected)?;
        text.get_or_insert_with(String::new).push_str(part);
    }
    Ok(text)
}

pub(crate) fn read_text() -> Result<Option<String>, ClipboardError> {
    at_revision(|pb, _| unsafe { plain_text(&describe(pb)?, MAX_BACKUP_BYTES) })
        .map(|(text, _)| text)
}

unsafe fn reference(items: &[Item]) -> Result<Option<ClipboardContent>, ClipboardError> {
    if items
        .iter()
        .any(|i| i.offers(TRANSIENT_TYPE_UTI) || i.offers(AUTO_GENERATED_TYPE_UTI))
    {
        return Ok(None);
    }
    let mut files = Vec::new();
    let mut budget = MAX_BYTES as usize;
    for item in items.iter().filter(|item| item.offers("public.file-url")) {
        let bytes = item.bytes("public.file-url", &mut budget)?;
        let value = std::str::from_utf8(&bytes).map_err(|_| ClipboardError::Protected)?;
        if let Some(path) = url::Url::parse(value)
            .ok()
            .and_then(|url| url.to_file_path().ok())
        {
            files.push(path);
        }
        if files.len() > MAX_REFERENCES {
            return Err(ClipboardError::TooLarge);
        }
    }
    if !files.is_empty() {
        return Ok(Some(ClipboardContent::Files(files)));
    }
    for (format, ext) in [
        ("public.png", "png"),
        ("public.tiff", "tiff"),
        ("public.jpeg", "jpg"),
    ] {
        if let Some(item) = items.iter().find(|item| item.offers(format)) {
            let data = item.bytes(format, &mut budget)?;
            if data.is_empty() {
                return Err(ClipboardError::Unavailable("empty image".into()));
            }
            return Ok(Some(ClipboardContent::Image(data, ext)));
        }
    }
    Ok(plain_text(items, budget)?.map(ClipboardContent::Text))
}

pub(crate) fn read_reference() -> Result<Option<ClipboardContent>, &'static str> {
    let result = at_revision(|pb, revision| unsafe {
        if LEDGER.contains(board_id(pb), revision) {
            return Ok(None);
        }
        reference(&describe(pb)?)
    });
    match result {
        Ok((content, _)) => Ok(content),
        Err(ClipboardError::Protected) => Ok(None),
        Err(ClipboardError::TooLarge) => Ok(Some(ClipboardContent::TooLarge)),
        Err(_) => Err("captureFailed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::insertion::owned_clipboard::{write_text, WriteIntent, WriteOutcome};

    #[test]
    fn replacing_the_board_during_a_read_never_adopts_the_new_revision() {
        let prior = write_text("before", None, WriteIntent::Explicit).unwrap();
        let WriteOutcome::Written(before) = prior else {
            panic!("initial write")
        };
        let result = at_revision(|pb, revision| unsafe {
            assert_eq!(revision, before.revision);
            let first = plain_text(&describe(pb)?, MAX_BACKUP_BYTES)?;
            assert_eq!(first.as_deref(), Some("before"));
            assert!(matches!(
                write_text("after", Some(revision), WriteIntent::Explicit),
                Ok(WriteOutcome::Written(_))
            ));
            Ok(first)
        });
        assert_eq!(result, Err(ClipboardError::OwnershipLost));
        assert_eq!(read_text().unwrap().as_deref(), Some("after"));
    }
}
