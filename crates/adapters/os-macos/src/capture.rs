use crate::{Accessibility, Document, editor};
use openless_dictation_contract::*;
use openless_os_common::CaptureControls;
use openless_values::BoxFuture;
use std::{ffi::c_void, sync::Arc};

unsafe extern "C" {
    fn ol_capture_output(cue: bool) -> *mut c_void;
    fn ol_end_output(handle: *mut c_void);
    fn ol_insertion(restore: bool, paste: bool);
}
struct Output(*mut c_void);
// The lease has one owner. Its native destructor synchronizes with cue completion.
unsafe impl Send for Output {}
impl Drop for Output {
    fn drop(&mut self) {
        unsafe { ol_end_output(self.0) };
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
        if mute {
            // Output mute is best-effort and independent of microphone availability.
            Ok(Some(Box::new(Output(unsafe { ol_capture_output(cue) }))))
        } else {
            if cue {
                crate::cue()
            }
            Ok(None)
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
