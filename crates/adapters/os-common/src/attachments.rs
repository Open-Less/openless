use openless_assist_contract::{AssistError, Attachment, AttachmentSource};
use openless_values::{BoxFuture, LocationId};
use std::{
    collections::HashMap,
    fs::File,
    io::Read,
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
/// Restrict reads to files the user actually picked, even if the path later changes.
#[derive(Default)]
pub struct Attachments(Mutex<HashMap<LocationId, (File, String)>>);
impl Attachments {
    pub fn grant(&self, path: &Path) -> Result<LocationId, AssistError> {
        static ID: AtomicU64 = AtomicU64::new(100);
        let file = File::open(path).map_err(|_| AssistError::AttachmentUnavailable)?;
        if !file.metadata().is_ok_and(|m| m.is_file()) {
            return Err(AssistError::AttachmentUnavailable);
        }
        let extension = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let id = LocationId(ID.fetch_add(1, Ordering::Relaxed));
        self.0.lock().unwrap().insert(id, (file, extension));
        Ok(id)
    }
    pub fn revoke(&self, id: LocationId) {
        self.0.lock().unwrap().remove(&id);
    }
}
impl AttachmentSource for Attachments {
    fn read(&self, id: LocationId, limit: u64) -> BoxFuture<'_, Result<Attachment, AssistError>> {
        Box::pin(async move {
            use std::io::Seek;
            let mut files = self.0.lock().unwrap();
            let (file, extension) = files
                .get_mut(&id)
                .ok_or(AssistError::AttachmentUnavailable)?;
            file.rewind()
                .map_err(|_| AssistError::AttachmentUnavailable)?;
            let mut contents = Vec::new();
            file.take(limit.saturating_add(1))
                .read_to_end(&mut contents)
                .map_err(|_| AssistError::AttachmentUnavailable)?;
            if contents.len() as u64 > limit {
                return Err(AssistError::AttachmentTooLarge);
            }
            Ok(Attachment {
                media_type: media_type(&contents, extension).into(),
                contents,
            })
        })
    }
}

fn media_type(bytes: &[u8], extension: &str) -> &'static str {
    match bytes {
        [0x89, b'P', b'N', b'G', 13, 10, 26, 10, ..] => "image/png",
        [0xff, 0xd8, 0xff, ..] => "image/jpeg",
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => "image/webp",
        _ if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") => "image/gif",
        _ if bytes.starts_with(b"%PDF-") => "application/pdf",
        _ => match extension {
            "md" => "text/markdown",
            "txt" => "text/plain",
            "json" => "application/json",
            _ => "application/octet-stream",
        },
    }
}
