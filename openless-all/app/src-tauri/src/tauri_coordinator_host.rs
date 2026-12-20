//! Android owns the overlay. Keep session state here and notify the activity over JNI.
use crate::types::{CapsulePayload, CapsuleStyle};
use openless_core::BackendEvent;
use parking_lot::Mutex;
use std::{future::Future, sync::Arc};
use tauri::{AppHandle, Emitter, Manager};
#[path = "capsule_snapshot.rs"]
mod capsule_snapshot;
use capsule_snapshot::CapsuleSnapshotState;

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CapsuleSnapshot {
    #[serde(flatten)]
    pub(crate) payload: CapsulePayload,
    pub(crate) transcript: String,
    pub(crate) sequence: u64,
    pub(crate) revision: u64,
    pub(crate) payload_revision: u64,
}

#[derive(Clone)]
pub(crate) struct TauriCoordinatorHost {
    app: crate::core_adapters::AppHandleSlot,
    snapshot: Arc<Mutex<CapsuleSnapshotState>>,
    style: Arc<Mutex<CapsuleStyle>>,
}

impl TauriCoordinatorHost {
    pub(crate) fn new(app: crate::core_adapters::AppHandleSlot) -> Self {
        Self {
            app,
            snapshot: Default::default(),
            style: Default::default(),
        }
    }

    pub(crate) fn bind(&self, app: AppHandle) {
        app.manage(crate::core_adapters::VocabPlacementState::default());
        *self.app.lock() = Some(app);
    }

    fn app(&self) -> Option<AppHandle> {
        self.app.lock().clone()
    }

    pub(crate) fn is_bound(&self) -> bool {
        self.app.lock().is_some()
    }

    pub(crate) fn cached_capsule_style(&self) -> CapsuleStyle {
        *self.style.lock()
    }

    pub(crate) fn capsule_snapshot(&self) -> Option<CapsuleSnapshot> {
        let snapshot = self.snapshot.lock().clone();
        if snapshot.pending_payload_revision.is_some()
            || snapshot.payload_revision != snapshot.revision
        {
            return None;
        }
        let mut payload = snapshot.payload?;
        payload.session_id = snapshot.session_id.clone();
        Some(CapsuleSnapshot {
            payload,
            transcript: snapshot.text,
            sequence: snapshot.sequence,
            revision: snapshot.revision,
            payload_revision: snapshot.payload_revision,
        })
    }

    pub(crate) fn capsule_feedback_revision(&self) -> Option<u64> {
        let snapshot = self.snapshot.lock();
        snapshot
            .pending_payload_revision
            .is_none()
            .then_some(snapshot.revision)
    }

    pub(crate) fn capsule_revision(&self) -> u64 {
        self.snapshot.lock().revision
    }

    pub(crate) fn commit_capsule_payload(
        &self,
        payload: &CapsulePayload,
        captured_revision: u64,
    ) -> bool {
        self.snapshot
            .lock()
            .commit_capsule_payload(payload, captured_revision)
    }

    pub(crate) fn expire_terminal_capsule(&self) -> Option<CapsulePayload> {
        self.snapshot.lock().expire_terminal_capsule()
    }

    pub(crate) fn record_backend_event(&self, event: &BackendEvent) {
        self.snapshot.lock().record_backend_event(event);
    }

    pub(crate) fn cache_capsule_style(&self, style: CapsuleStyle) {
        *self.style.lock() = style;
    }

    pub(crate) fn run_on_main_thread<F>(&self, task: F) -> Result<(), String>
    where
        F: FnOnce() + Send + 'static,
    {
        {
            let app = self
                .app()
                .ok_or_else(|| "Tauri AppHandle is not bound".to_string())?;
            app.run_on_main_thread(task)
                .map_err(|error| error.to_string())
        }
    }

    pub(crate) fn spawn<F>(&self, future: F) -> tauri::async_runtime::JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        tauri::async_runtime::spawn(future)
    }

    pub(crate) fn spawn_blocking<F, R>(&self, task: F) -> tauri::async_runtime::JoinHandle<R>
    where
        F: FnOnce() -> R + Send + 'static,
        R: Send + 'static,
    {
        tauri::async_runtime::spawn_blocking(task)
    }

    pub(crate) fn block_on<F: Future>(&self, future: F) -> F::Output {
        tauri::async_runtime::block_on(future)
    }

    pub(crate) fn show_voice_edit(&self) -> Result<(), String> {
        let app = self
            .app()
            .ok_or_else(|| "Tauri AppHandle is not bound yet".to_string())?;
        crate::show_voice_edit_window(&app)
    }

    pub(crate) fn hide_voice_edit(&self) {
        if let Some(app) = self.app() {
            crate::hide_voice_edit_window(&app);
        }
    }

    pub(crate) fn show_main_window(&self) {
        let Some(app) = self.app() else {
            return;
        };
        let app_for_main = app.clone();
        let _ = app.run_on_main_thread(move || crate::show_main_window(&app_for_main));
    }

    pub(crate) fn activate_style_pack_by_id(
        &self,
        coordinator: &crate::coordinator::Coordinator,
        pack_id: &str,
    ) -> Result<crate::types::StylePack, String> {
        let app = self
            .app()
            .ok_or_else(|| "Tauri AppHandle is not bound".to_string())?;
        crate::commands::activate_style_pack_by_id(coordinator, &app, pack_id)
    }

    pub(crate) fn emit_capsule_state_to_main(&self, payload: &crate::types::CapsulePayload) {
        if let Some(app) = self.app() {
            let _ = app.emit_to("main", "capsule:state", payload);
        }
    }

    pub(crate) async fn switch_to_ascii(
        &self,
    ) -> Result<
        Option<crate::unicode_keystroke::PreviousInputSource>,
        crate::unicode_keystroke::TisError,
    > {
        let app = self.app().ok_or_else(|| {
            crate::unicode_keystroke::TisError::MainThreadDispatch(
                "Tauri AppHandle is not bound".to_string(),
            )
        })?;
        crate::unicode_keystroke::switch_to_ascii(&app).await
    }

    pub(crate) async fn restore_input_source(
        &self,
        previous: Option<crate::unicode_keystroke::PreviousInputSource>,
    ) -> Result<(), crate::unicode_keystroke::TisError> {
        let app = self.app().ok_or_else(|| {
            crate::unicode_keystroke::TisError::MainThreadDispatch(
                "Tauri AppHandle is not bound".to_string(),
            )
        })?;
        crate::unicode_keystroke::restore_input_source(&app, previous).await
    }
}
