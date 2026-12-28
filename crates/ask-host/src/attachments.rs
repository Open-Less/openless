use openless_core::{
    ask::{self, AskTurnKey},
    ask_attachment::{
        AttachmentContent, AttachmentError, AttachmentKind, AttachmentMetadata,
        AttachmentPreviewSummary, AttachmentReader as _, AttachmentRegistry, AttachmentState,
        FileKind, ImageMime,
    },
    BackendError, BackendErrorCode,
};
use std::sync::Arc;
use uuid::Uuid;
fn error(code: BackendErrorCode, message: &str) -> BackendError {
    BackendError::new(code, message.to_owned())
}

pub struct AttachmentPort(pub Arc<AttachmentRegistry>);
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
pub fn metadata(value: &AttachmentMetadata) -> Result<ask::AskAttachmentMetadata, BackendError> {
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
pub fn attachment_error(value: AttachmentError) -> BackendError {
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
pub fn kind(name: &str) -> Result<FileKind, AttachmentError> {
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
