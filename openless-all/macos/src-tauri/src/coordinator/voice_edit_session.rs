//! Bind Voice Edit to the original macOS editor and the host's guarded paste path.
use super::Inner;
use crate::{host_document::NativeVoiceEditTarget, types::InsertStatus};
use openless_core::{HistoryInsertStatus, TextSelection};
use openless_tauri_shared::coordinator::voice_edit_session::{self, VoiceEditHost};
use parking_lot::Mutex;

pub(super) use voice_edit_session::{
    can_close, cancel, commit, finish_dictation, finish_instruction, from_overlay, snapshot, start,
    start_instruction,
};
pub(super) type VoiceEditHostState = voice_edit_session::VoiceEditHostState<NativeVoiceEditTarget>;

impl VoiceEditHost for Inner {
    type Target = NativeVoiceEditTarget;
    fn backend(&self) -> &openless_core::OpenLessBackend {
        &self.backend
    }
    fn state(&self) -> &Mutex<VoiceEditHostState> {
        &self.voice_edit_host
    }
    fn set_interactive(&self, interactive: bool) {
        self.host.set_voice_edit_interactive(interactive);
    }
    fn capture_target(&self) -> Result<(String, Option<TextSelection>, Self::Target), String> {
        crate::host_document::capture_voice_edit_target()
    }
    fn apply_target(
        &self,
        target: &Self::Target,
        text: &str,
    ) -> Result<HistoryInsertStatus, String> {
        let mut status = HistoryInsertStatus::Inserted;
        crate::host_document::apply_voice_edit_target(target, text, |text, still_current| {
            let preferences = self.backend.get_preferences();
            match self.inserter.insert_guarded(
                text,
                preferences.restore_clipboard_after_paste,
                preferences.paste_shortcut,
                None,
                still_current,
            ) {
                InsertStatus::Inserted => Ok(()),
                InsertStatus::PasteSent => {
                    status = HistoryInsertStatus::PasteSent;
                    Ok(())
                }
                InsertStatus::CopiedFallback => Err("voiceEditInsertFallback".into()),
                InsertStatus::Failed | InsertStatus::NotRequested => {
                    Err("voiceEditInsertFailed".into())
                }
            }
        })?;
        Ok(status)
    }
}
