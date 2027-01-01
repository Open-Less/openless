use super::{send_bool_message, unknown_write, wait_target};
use crate::clipboard::{LinuxClipboard, Receipt as Offer, WriteGuard};
use openless_core::text_delivery::{
    lease::{ClipboardSnapshot, DEFAULT_CONSUMPTION_WINDOW},
    material_delivery::input_method::{InputMethod, Receipt},
};
use openless_core::{BackendError, BackendErrorCode};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) struct FcitxMaterials<'a> {
    ticket: &'a str,
    cancelled: &'a std::sync::Arc<AtomicBool>,
    clipboard: &'a LinuxClipboard,
    image: Option<ImageOffer>,
}

struct ImageOffer {
    original: (ClipboardSnapshot, u64),
    receipt: Offer,
}

fn revoked() -> BackendError {
    BackendError::new(
        BackendErrorCode::Cancelled,
        "Fcitx material target or offer was revoked",
    )
}

impl<'a> FcitxMaterials<'a> {
    pub(super) fn begin(
        ticket: &'a str,
        cancelled: &'a std::sync::Arc<AtomicBool>,
        clipboard: &'a LinuxClipboard,
    ) -> Result<Self, BackendError> {
        let target = Self {
            ticket,
            cancelled,
            clipboard,
            image: None,
        };
        target.active()?;
        if !send_bool_message("BeginMaterialDelivery", |message| message.append1(ticket))? {
            return Err(revoked());
        }
        Ok(target)
    }

    fn active(&self) -> Result<(), BackendError> {
        if self.cancelled.load(Ordering::Acquire) || crate::session_lifecycle::capture_blocked() {
            return Err(revoked());
        }
        Ok(())
    }
}

impl InputMethod for FcitxMaterials<'_> {
    fn commit(&mut self, text: &str) -> Result<Receipt, BackendError> {
        self.active()?;
        if !send_bool_message("CommitDictationMaterial", |message| {
            message.append2(self.ticket, text)
        })
        .map_err(unknown_write)?
        {
            return Err(revoked());
        }
        Ok(if wait_target("MaterialTargetStatus", self.ticket) {
            Receipt::Observed
        } else {
            Receipt::Unconfirmed
        })
    }

    fn paste_image(&mut self, path: &Path) -> Result<Option<Receipt>, BackendError> {
        self.active()?;
        if !wait_target("MaterialTargetStatus", self.ticket) {
            return Err(revoked());
        }
        let (previous, guard) = match &self.image {
            Some(image) => (None, WriteGuard::Owned(image.receipt.clone())),
            None => match self.clipboard.backup(None) {
                Ok((backup, revision)) => (
                    Some((backup, revision)),
                    WriteGuard::Revision(revision, Some(self.cancelled.clone())),
                ),
                Err(error) => {
                    log::warn!("[insertion] image offer unavailable: {:?}", error.code);
                    return Ok(None);
                }
            },
        };
        self.active()?;
        let receipt = match self.clipboard.write_image(path, guard) {
            Ok(Some(receipt)) => receipt,
            Ok(None) => return Err(revoked()),
            Err(error) if error.code == BackendErrorCode::Unsupported => return Ok(None),
            Err(error) => return Err(error),
        };
        let original = previous
            .or_else(|| self.image.take().map(|image| image.original))
            .expect("every image offer has a backup");
        self.image = Some(ImageOffer {
            original,
            receipt: receipt.clone(),
        });
        if !self.clipboard.owns(&receipt) {
            return Err(revoked());
        }
        self.active()?;
        let result = send_bool_message("PasteDictationTarget", |message| {
            message.append1(self.ticket)
        });
        if matches!(result, Ok(false)) {
            return Err(revoked());
        }
        // A lost D-Bus reply can still leave the client reading the offer.
        std::thread::sleep(DEFAULT_CONSUMPTION_WINDOW);
        result.map_err(unknown_write)?;
        Ok(Some(if wait_target("MaterialTargetStatus", self.ticket) {
            Receipt::Dispatched
        } else {
            Receipt::Unconfirmed
        }))
    }

    fn borrowed_revision(&self) -> Option<u64> {
        self.image.as_ref().map(|image| image.original.1)
    }

    fn restore_if_owned(&mut self) -> Result<(), BackendError> {
        if let Some(image) = self.image.take() {
            self.clipboard
                .restore_if_owned(image.original.0, &image.receipt)?;
        }
        Ok(())
    }
}
