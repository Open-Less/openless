use super::*;
use base64::Engine;
use openless_core::ask_attachment::{AttachmentError, FileKind};
#[cfg(test)]
use openless_core::ask_attachment::{self as attachment, AttachmentRegistry};
use std::io::Read;

#[path = "../../../../app/hosts/ask_attachments.rs"]
mod shared;
pub(super) use shared::AttachmentPort;
pub(crate) use shared::pdf_worker;
use shared::{attachment_error, kind, metadata, prepare};

fn dropped(name: &str, encoded: &str) -> Result<(FileKind, Vec<u8>), AttachmentError> {
    let kind = kind(name)?;
    if kind == FileKind::Pdf {
        return Err(AttachmentError::UnsupportedFile);
    }
    if encoded.len() > kind.max_bytes().div_ceil(3) * 4 {
        return Err(AttachmentError::ImageTooLarge);
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|_| AttachmentError::ImageInvalid)?;
    if bytes.len() > kind.max_bytes() {
        return Err(AttachmentError::ImageTooLarge);
    }
    Ok((kind, bytes))
}
static PICKER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
struct Picker;
impl Drop for Picker {
    fn drop(&mut self) {
        PICKER.store(false, std::sync::atomic::Ordering::Release);
    }
}
impl AskHost {
    pub(super) fn attachment_command(
        &self,
        runtime: &tokio::runtime::Runtime,
        command: &str,
        id: Uuid,
        args: &Value,
    ) -> Result<Value, BackendError> {
        match command {
            "ask_remove_attachment" | "ask_get_attachment_preview" => {
                let _gate = self.gate.lock().unwrap();
                self.require(id)?;
                let scope = self
                    .registry
                    .scope(&id.to_string())
                    .map_err(attachment_error)?;
                let attachment: Uuid = arg(args, "attachmentId")?;
                if command == "ask_get_attachment_preview" {
                    return Ok(json!(scope
                        .preview(&attachment.to_string())
                        .map_err(attachment_error)?));
                }
                if scope.remove(&attachment.to_string()) {
                    self.service.publish_attachment_removed(id, attachment)?;
                }
                Ok(Value::Null)
            }
            "ask_add_dropped_image" | "ask_add_attachment" => {
                let (name, kind, bytes) = if command == "ask_add_dropped_image" {
                    let name: String = arg(args, "displayName")?;
                    let (kind, bytes) = dropped(&name, &arg::<String>(args, "dataBase64")?)
                        .map_err(attachment_error)?;
                    (name, kind, bytes)
                } else {
                    if PICKER.swap(true, std::sync::atomic::Ordering::AcqRel) {
                        return Err(attachment_error(AttachmentError::PickerBusy));
                    }
                    let _picker = Picker;
                    let path = openless_linux_host::pick_via_portal(
                        openless_linux_host::PortalPickerMode::OpenFile {
                            title: "Add Ask attachment (PNG, JPEG, PDF)",
                            filter_label: "Files",
                            glob: "*",
                        },
                    )
                    .map_err(|_| attachment_error(AttachmentError::PickerUnavailable))?;
                    let Some(path) = path else {
                        return Ok(Value::Null);
                    };
                    let name = path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .ok_or_else(|| attachment_error(AttachmentError::UnsupportedFile))?
                        .to_owned();
                    let kind = kind(&name).map_err(attachment_error)?;
                    // Only picker-returned paths are accepted; IPC never grants
                    // arbitrary filesystem reads. Reject pipes/devices before read.
                    use std::os::unix::fs::OpenOptionsExt;
                    let file = std::fs::OpenOptions::new()
                        .read(true)
                        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_CLOEXEC)
                        .open(&path)
                        .map_err(|_| attachment_error(AttachmentError::FileUnreadable))?;
                    let info = file
                        .metadata()
                        .map_err(|_| attachment_error(AttachmentError::FileUnreadable))?;
                    if !info.is_file() || info.len() > kind.max_bytes() as u64 {
                        return Err(attachment_error(AttachmentError::FileUnreadable));
                    }
                    let mut bytes = Vec::new();
                    file.take((kind.max_bytes() + 1) as u64)
                        .read_to_end(&mut bytes)
                        .map_err(|_| attachment_error(AttachmentError::FileUnreadable))?;
                    if bytes.len() > kind.max_bytes() {
                        return Err(attachment_error(AttachmentError::FileUnreadable));
                    }
                    (name, kind, bytes)
                };
                let pending = {
                    let _gate = self.gate.lock().unwrap();
                    self.require(id)?;
                    let scope = self
                        .registry
                        .scope(&id.to_string())
                        .map_err(attachment_error)?;
                    let pending = scope
                        .begin_file(name.chars().take(255).collect(), kind)
                        .map_err(attachment_error)?;
                    self.service
                        .publish_attachment(id, metadata(pending.metadata())?, true)?;
                    pending
                };
                let result = runtime.block_on(async {
                    let _slot = pending.processing_slot().await?;
                    let mut cancellation = pending.cancellation();
                    tokio::select! {
                        biased;
                        _ = cancellation.changed() => Err(AttachmentError::Cancelled),
                        result = prepare(kind,bytes) => result,
                    }
                });
                let _gate = self.gate.lock().unwrap();
                self.require(id)?;
                let value = pending
                    .finish(result)
                    .ok_or_else(|| attachment_error(AttachmentError::Cancelled))?;
                self.service
                    .publish_attachment(id, metadata(&value)?, false)?;
                Ok(json!(value))
            }
            _ => Err(error(
                BackendErrorCode::Unsupported,
                "Unsupported Ask command",
            )),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dropped_files_validate_type_and_encoding_before_decode() {
        assert!(dropped("secret.pdf", "AA==").is_err());
        assert!(dropped("photo.png", "not base64").is_err());
        assert_eq!(kind("photo.JPEG").unwrap(), FileKind::Jpeg);
    }
    #[test]
    fn ended_conversations_cannot_supply_attachments() {
        let registry = Arc::new(AttachmentRegistry::default());
        let id = Uuid::new_v4();
        let scope = registry.open_conversation(&id.to_string());
        let selected = scope
            .register_selection(attachment::SelectedText::new("reference".into(), None).unwrap())
            .unwrap();
        let attachment = Uuid::parse_str(&selected.attachment_id).unwrap();
        let port = AttachmentPort(registry.clone());
        let key = AskTurnKey {
            conversation_id: id,
            turn_id: Uuid::new_v4(),
        };
        assert_eq!(
            ask::AttachmentReader::acquire(&port, key, &[attachment])
                .unwrap()
                .len(),
            1
        );
        ask::AttachmentReader::end_conversation(&port, id);
        assert!(ask::AttachmentReader::acquire(&port, key, &[attachment]).is_err());
    }
}
