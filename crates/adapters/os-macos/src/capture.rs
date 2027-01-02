use crate::{Accessibility, Document, editor};
use openless_dictation_contract::*;
use openless_os_common::CaptureControls;
use openless_values::BoxFuture;
use std::sync::Arc;

unsafe extern "C" {
    fn ol_mute(restore: u32) -> u32;
    fn ol_insertion(restore: bool, paste: bool);
}
struct Output(u32);
impl Drop for Output {
    fn drop(&mut self) {
        unsafe { ol_mute(self.0) };
    }
}

pub struct Controls(pub Arc<Document<Accessibility>>);
impl CaptureControls for Controls {
    fn begin(
        &self,
        mute: bool,
        cue: bool,
        insertion: InsertionSettings,
    ) -> Result<Option<Box<dyn Send>>, AudioError> {
        if crate::isolated() {
            return Err(AudioError::PermissionDenied);
        }
        unsafe {
            ol_insertion(
                insertion.restore_clipboard,
                insertion.mode == InsertionMode::Paste,
            )
        }
        if cue {
            crate::cue()
        }
        if !mute {
            return Ok(None);
        }
        match unsafe { ol_mute(0) } {
            0 => Err(AudioError::DeviceLost),
            u32::MAX => Ok(None),
            n => Ok(Some(Box::new(Output(n)))),
        }
    }
    fn end_cue(&self) {
        if !crate::isolated() {
            crate::cue()
        }
    }
    fn auto_enter(
        &self,
        edit: EditReceipt,
        delay_ms: u32,
    ) -> BoxFuture<'_, Result<(), AudioError>> {
        Box::pin(editor::auto_enter(&self.0, edit, delay_ms))
    }
}
