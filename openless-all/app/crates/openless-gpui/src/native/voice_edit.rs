//! Use the same frozen document target and final commit reservation as the desktop host.
use crate::{host_document::NativeVoiceEditTarget, types::InsertStatus};
use openless_core::{HistoryInsertStatus, OpenLessBackend, TextSelection};
use openless_tauri_shared::coordinator::voice_edit_session::{VoiceEditHost, VoiceEditHostState};
use parking_lot::Mutex;
use std::sync::Arc;

use openless_core::{SessionId, VoiceEditSnapshot};
use openless_tauri_shared::coordinator::voice_edit_session as session;

pub struct Editor(Arc<Host>);

struct Host {
    backend: Arc<OpenLessBackend>,
    state: Mutex<VoiceEditHostState<NativeVoiceEditTarget>>,
}

impl Editor {
    pub fn new(backend: Arc<OpenLessBackend>) -> Self {
        Self(Arc::new(Host {
            backend,
            state: Mutex::default(),
        }))
    }

    pub async fn start(&self) -> Result<VoiceEditSnapshot, String> {
        session::start(&self.0).await
    }

    pub async fn snapshot(&self) -> Option<VoiceEditSnapshot> {
        session::snapshot(&self.0)
    }

    pub async fn action(&self, name: &str, id: SessionId) -> Result<VoiceEditSnapshot, String> {
        match name {
            "finalize_voice_edit_dictation" => session::finish_dictation(&self.0, id).await,
            "start_voice_edit_instruction" => session::start_instruction(&self.0, id).await,
            "finalize_voice_edit_instruction" => session::finish_instruction(&self.0, id).await,
            "commit_voice_edit" => session::commit(&self.0, id).await,
            "cancel_voice_edit_session" => session::cancel(&self.0, Some(id))
                .await?
                .ok_or_else(|| "voiceEditSessionUnavailable".into()),
            _ => Err("voiceEditSessionUnavailable".into()),
        }
    }
}

impl VoiceEditHost for Host {
    type Target = NativeVoiceEditTarget;

    fn backend(&self) -> &OpenLessBackend {
        &self.backend
    }

    fn state(&self) -> &Mutex<VoiceEditHostState<Self::Target>> {
        &self.state
    }

    // The GPUI panel is interactive only while its session is visible.
    fn set_interactive(&self, _: bool) {}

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
            let prefs = self.backend.get_preferences();
            match crate::insertion::TextInserter::new().insert_guarded(
                text,
                prefs.restore_clipboard_after_paste,
                prefs.paste_shortcut,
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
