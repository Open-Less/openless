use super::*;
use base64::Engine;
use openless_core::ask_attachment::{
    self as attachment, AttachmentContent, AttachmentError, AttachmentKind, AttachmentMetadata,
    AttachmentPreviewSummary, AttachmentReader as _, AttachmentRegistry, AttachmentState, FileKind,
    ImageMime,
};
use std::io::Read;

pub(super) struct AttachmentPort(pub Arc<AttachmentRegistry>);
impl ask::AttachmentReader for AttachmentPort {
    fn consume(&self, id: Uuid, ids: &[Uuid]) {
        if let Ok(scope) = self.0.scope(&id.to_string()) {
            for id in ids {
                scope.remove(&id.to_string());
            }
        }
    }
    fn acquire(
        &self,
        turn: AskTurnKey,
        ids: &[Uuid],
    ) -> Result<Vec<ask::AskAttachment>, BackendError> {
        let ids = ids.iter().map(Uuid::to_string).collect::<Vec<_>>();
        let lease = self
            .0
            .lease(
                &turn.conversation_id.to_string(),
                &turn.turn_id.to_string(),
                &ids,
            )
            .map_err(attachment_error)?;
        Ok(lease
            .attachments()
            .iter()
            .map(|entry| match entry.content() {
                AttachmentContent::Selection(text) => ask::AskAttachment::Selection {
                    text: Arc::from(text.text()),
                },
                AttachmentContent::Pdf(pdf) => ask::AskAttachment::Pdf {
                    pages: pdf
                        .pages()
                        .iter()
                        .map(|page| ask::AskPdfPage {
                            number: page.page_number,
                            text: Arc::from(page.text.as_str()),
                        })
                        .collect(),
                },
                AttachmentContent::Image(image) => {
                    let (width, height) = image.dimensions();
                    ask::AskAttachment::Image(ask::AskImage {
                        mime: match image.mime() {
                            ImageMime::Png => ask::AskImageMime::Png,
                            ImageMime::Jpeg => ask::AskImageMime::Jpeg,
                        },
                        bytes: Arc::from(image.bytes()),
                        width,
                        height,
                    })
                }
            })
            .collect())
    }
    fn end_conversation(&self, id: Uuid) {
        self.0.end_conversation(&id.to_string());
    }
}
fn metadata(value: &AttachmentMetadata) -> Result<ask::AskAttachmentMetadata, BackendError> {
    Ok(ask::AskAttachmentMetadata {
        attachment_id: Uuid::parse_str(&value.attachment_id)
            .map_err(|_| error(BackendErrorCode::Internal, "Invalid attachment ID"))?,
        kind: match value.kind {
            AttachmentKind::Selection => ask::AskAttachmentKind::Selection,
            AttachmentKind::Image => ask::AskAttachmentKind::Image,
            AttachmentKind::Pdf => ask::AskAttachmentKind::Pdf,
        },
        display_name: value.display_name.clone(),
        preview: value.preview.as_ref().map(|preview| match preview {
            AttachmentPreviewSummary::Selection { text, has_more } => {
                ask::AskAttachmentPreview::Selection {
                    excerpt: text.clone(),
                    has_more: *has_more,
                }
            }
            AttachmentPreviewSummary::Image {
                width,
                height,
                thumbnail_available,
            } => ask::AskAttachmentPreview::Image {
                width: *width,
                height: *height,
                thumbnail_available: *thumbnail_available,
            },
        }),
        page_count: value.page_count,
        source_app: value.source_app.clone(),
        state: match value.state {
            AttachmentState::Processing => ask::AskAttachmentStatus::Processing,
            AttachmentState::Ready => ask::AskAttachmentStatus::Ready,
            AttachmentState::Error => ask::AskAttachmentStatus::Error,
        },
        error: value
            .error
            .as_ref()
            .map(|error| attachment_error(error.code)),
    })
}
fn attachment_error(value: AttachmentError) -> BackendError {
    error(
        match value {
            AttachmentError::Cancelled => BackendErrorCode::Cancelled,
            AttachmentError::PickerBusy | AttachmentError::CapacityExceeded => {
                BackendErrorCode::Busy
            }
            AttachmentError::NotFound | AttachmentError::NotReady => BackendErrorCode::InvalidState,
            AttachmentError::PickerUnavailable | AttachmentError::PdfUnavailable => {
                BackendErrorCode::Unsupported
            }
            _ => BackendErrorCode::InvalidArgument,
        },
        &value.to_string(),
    )
}
fn kind(name: &str) -> Result<FileKind, AttachmentError> {
    match std::path::Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => Ok(FileKind::Png),
        "jpg" | "jpeg" => Ok(FileKind::Jpeg),
        "pdf" => Ok(FileKind::Pdf),
        _ => Err(AttachmentError::UnsupportedFile),
    }
}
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
async fn prepare(kind: FileKind, bytes: Vec<u8>) -> Result<AttachmentContent, AttachmentError> {
    if kind != FileKind::Pdf {
        return tokio::task::spawn_blocking(move || {
            attachment::decode_image(kind, bytes).map(AttachmentContent::Image)
        })
        .await
        .map_err(|_| AttachmentError::ImageInvalid)?;
    }
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut command = tokio::process::Command::new(
        std::env::current_exe().map_err(|_| AttachmentError::PdfUnavailable)?,
    );
    command
        .arg("--ask-pdf-worker")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    // Limits are installed in the child before any untrusted parser executes.
    unsafe {
        command.pre_exec(|| {
            for (resource, limit) in [
                (libc::RLIMIT_AS, 768 * 1024 * 1024),
                (libc::RLIMIT_CPU, 8),
                (libc::RLIMIT_FSIZE, 0),
                (libc::RLIMIT_CORE, 0),
            ] {
                let value = libc::rlimit {
                    rlim_cur: limit,
                    rlim_max: limit,
                };
                if libc::setrlimit(resource, &value) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    let mut child = command
        .spawn()
        .map_err(|_| AttachmentError::PdfUnavailable)?;
    let mut input = child.stdin.take().ok_or(AttachmentError::PdfUnavailable)?;
    let output = child.stdout.take().ok_or(AttachmentError::PdfUnavailable)?;
    let result = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        let write = async {
            input.write_all(&bytes).await?;
            input.shutdown().await
        };
        let read = async {
            let mut reply = Vec::new();
            output
                .take((attachment::pdf::MAX_WORKER_REPLY_BYTES + 1) as u64)
                .read_to_end(&mut reply)
                .await?;
            Ok::<_, std::io::Error>(reply)
        };
        let (_, reply) =
            tokio::try_join!(write, read).map_err(|_| AttachmentError::PdfUnavailable)?;
        if !child
            .wait()
            .await
            .map_err(|_| AttachmentError::PdfUnavailable)?
            .success()
        {
            return Err(AttachmentError::PdfUnavailable);
        }
        attachment::pdf::read_worker_reply(&reply).map(AttachmentContent::Pdf)
    })
    .await
    .map_err(|_| AttachmentError::PdfTimedOut)?;
    result
}

pub(crate) fn pdf_worker() -> i32 {
    // The parent installs limits with pre_exec. Refuse accidental direct use
    // without a bounded address space and CPU time.
    let limits = unsafe {
        let mut memory: libc::rlimit = std::mem::zeroed();
        let mut cpu: libc::rlimit = std::mem::zeroed();
        if libc::getrlimit(libc::RLIMIT_AS, &mut memory) == 0
            && libc::getrlimit(libc::RLIMIT_CPU, &mut cpu) == 0
            && memory.rlim_cur <= 768 * 1024 * 1024
            && cpu.rlim_cur <= 8
        {
            Ok(())
        } else {
            Err(AttachmentError::PdfUnavailable)
        }
    };
    if attachment::pdf::write_worker_reply(
        limits,
        std::io::stdin().lock(),
        std::io::stdout().lock(),
    )
    .is_ok()
    {
        0
    } else {
        1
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
