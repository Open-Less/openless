use openless_core::ask_attachment::{
    self as attachment, AttachmentContent, AttachmentError, AttachmentKind, AttachmentMetadata,
    AttachmentPreviewSummary, AttachmentReader as _, AttachmentRegistry, AttachmentState, FileKind,
    ImageMime,
};
use openless_core::{
    ask::{self, AskTurnKey},
    BackendError, BackendErrorCode,
};
use std::sync::Arc;
use uuid::Uuid;

pub(crate) struct AttachmentPort(pub Arc<AttachmentRegistry>);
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
pub(super) fn metadata(
    value: &AttachmentMetadata,
) -> Result<ask::AskAttachmentMetadata, BackendError> {
    Ok(ask::AskAttachmentMetadata {
        attachment_id: Uuid::parse_str(&value.attachment_id)
            .map_err(|_| BackendError::new(BackendErrorCode::Internal, "Invalid attachment ID"))?,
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
pub(super) fn attachment_error(value: AttachmentError) -> BackendError {
    BackendError::new(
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
pub(super) fn kind(name: &str) -> Result<FileKind, AttachmentError> {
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
pub(super) async fn prepare(
    kind: FileKind,
    bytes: Vec<u8>,
) -> Result<AttachmentContent, AttachmentError> {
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
    #[cfg(target_os = "linux")]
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
    #[cfg(target_os = "linux")]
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
    #[cfg(not(target_os = "linux"))]
    let limits = openless_gpui_native::install_pdf_worker_limits()
        .map_err(|_| AttachmentError::PdfUnavailable);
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
