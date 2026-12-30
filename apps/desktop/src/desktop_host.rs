use crate::core_adapters::{AppHandleSlot, BackendSlot};
use openless_core::{BackendError, BackendErrorCode, HostAction, HostActions, OpenLessBackend};
use openless_ui::HostMessage;
use parking_lot::Mutex;
use std::{path::PathBuf, sync::Arc};

pub(crate) mod runtime {
    use std::{future::Future, sync::OnceLock};
    use tokio::runtime::Handle;
    pub use tokio::task::JoinHandle;
    static EXECUTOR: OnceLock<Handle> = OnceLock::new();
    pub fn install(handle: Handle) {
        EXECUTOR.set(handle).expect("one application executor");
    }
    #[cfg(windows)]
    pub fn try_handle() -> Option<&'static Handle> {
        EXECUTOR.get()
    }
    pub fn handle() -> &'static Handle {
        EXECUTOR.get().expect("host must be initialized")
    }
    pub fn spawn<F: Future + Send + 'static>(task: F) -> JoinHandle<F::Output>
    where
        F::Output: Send + 'static,
    {
        handle().spawn(task)
    }
    pub fn spawn_blocking<F, T>(task: F) -> JoinHandle<T>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        handle().spawn_blocking(task)
    }
}

#[derive(Default)]
pub(crate) struct Monitor {
    pub operation: Mutex<()>,
    pub recorder: Mutex<Option<crate::recorder::Recorder>>,
}
#[derive(Clone)]
pub(crate) struct AppHandle {
    backend: BackendSlot,
    pub messages: async_channel::Sender<HostMessage>,
    pub commands: tokio::sync::mpsc::UnboundedSender<HostMessage>,
    mic: Arc<Monitor>,
    #[cfg(windows)]
    pub(crate) placement: Arc<crate::core_adapters::VocabPlacementState>,
}
impl AppHandle {
    pub fn new(backend: BackendSlot, messages: async_channel::Sender<HostMessage>) -> Self {
        Self {
            backend,
            commands: openless_ui::command_sender(messages.clone()),
            messages,
            mic: Arc::default(),
            #[cfg(windows)]
            placement: Arc::default(),
        }
    }
    pub(crate) fn queue_action(&self, action: HostAction) -> Result<(), BackendError> {
        self.commands
            .send(HostMessage::Action(action))
            .map_err(|_| BackendError::new(BackendErrorCode::Platform, "Window host unavailable"))
    }

    #[cfg(windows)]
    pub(crate) fn try_action(&self, action: HostAction) -> Result<(), BackendError> {
        self.messages
            .try_send(HostMessage::Action(action))
            .map_err(|error| BackendError::new(BackendErrorCode::Platform, error.to_string()))
    }

    #[cfg(target_os = "macos")]
    pub fn run_on_main_thread(&self, work: impl FnOnce() + Send + 'static) -> anyhow::Result<()> {
        if unsafe { libc::pthread_main_np() } != 0 {
            work();
        } else {
            dispatch2::DispatchQueue::main().exec_async(work);
        }
        Ok(())
    }
}

pub(crate) fn config_dir(_: &AppHandle) -> anyhow::Result<PathBuf> {
    #[cfg(target_os = "macos")]
    let path =
        PathBuf::from(std::env::var_os("HOME").ok_or_else(|| anyhow::anyhow!("Missing HOME"))?)
            .join("Library/Application Support");
    #[cfg(windows)]
    let path = PathBuf::from(
        std::env::var_os("APPDATA").ok_or_else(|| anyhow::anyhow!("Missing APPDATA"))?,
    );
    Ok(path.join(crate::build_identity::BUNDLE_ID))
}
pub(crate) fn microphone(host: &AppHandle) -> &Monitor {
    &host.mic
}
pub(crate) fn backend(host: &AppHandle) -> Option<Arc<OpenLessBackend>> {
    host.backend.lock().as_ref()?.upgrade()
}

pub(crate) struct WindowActions {
    app: AppHandleSlot,
}
impl WindowActions {
    pub(crate) fn new(app: AppHandleSlot) -> Self {
        Self { app }
    }
}
impl HostActions for WindowActions {
    fn nonactivating_dictation_feedback(&self) -> bool {
        true
    }

    fn request(&self, action: HostAction) -> Result<(), BackendError> {
        let host = self.app.lock().clone().ok_or_else(|| {
            BackendError::new(BackendErrorCode::InvalidState, "Window host closed")
        })?;
        host.queue_action(action)
    }
}

struct MeterSink;
impl crate::recorder::AudioConsumer for MeterSink {
    fn consume_pcm_chunk(&self, _pcm: &[u8]) {}
}

pub fn monitor(host: &AppHandle, preview: openless_ui::MicrophonePreview) -> anyhow::Result<()> {
    use std::sync::atomic::Ordering;
    let Some(core) = backend(host) else {
        anyhow::bail!("Core unavailable")
    };
    let hub = crate::recorder::warm_capture_hub();
    anyhow::ensure!(
        !openless_desktop_audio::CaptureLease::active() && hub.begin_preview(),
        "Microphone busy"
    );
    let result = (|| {
        runtime::handle().block_on(
            core.stop_voice_activation(openless_core::VoiceActivationStopReason::Disabled),
        )?;
        let state = microphone(host);
        {
            let _operation = state.operation.lock();
            anyhow::ensure!(
                !openless_desktop_audio::CaptureLease::active(),
                "Microphone busy"
            );
            if let Some(existing) = state.recorder.lock().take() {
                existing.stop()
            }
            let value = preview.level;
            let update =
                Arc::new(move |level: f32| value.store(level.to_bits(), Ordering::Relaxed));
            let (recorder, _, _) = crate::recorder::Recorder::start(
                preview.device,
                Arc::new(MeterSink),
                update,
                None,
            )?;
            *state.recorder.lock() = Some(recorder);
        }
        while preview
            .renewal
            .recv_timeout(std::time::Duration::from_secs(3))
            .is_ok()
        {
            if state.recorder.lock().is_none() {
                break;
            }
        }
        let _operation = state.operation.lock();
        let recorder = state.recorder.lock().take();
        if let Some(recorder) = recorder {
            recorder.stop()
        }
        Ok(())
    })();
    hub.end_preview();
    if core.snapshot().running {
        let _ = runtime::handle().block_on(core.configure_voice_activation());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn permission_actions_keep_their_order_when_the_window_inbox_is_full() {
        let (sender, inbox) = async_channel::bounded(1);
        let host = AppHandle::new(crate::core_adapters::backend_slot(), sender);
        host.messages.try_send(HostMessage::Settings).unwrap();
        host.queue_action(HostAction::FocusMain).unwrap();
        host.queue_action(HostAction::OpenSystemSettings("microphone".into()))
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            assert!(matches!(inbox.recv().await, Ok(HostMessage::Settings)));
            assert!(matches!(
                inbox.recv().await,
                Ok(HostMessage::Action(HostAction::FocusMain))
            ));
            assert!(matches!(
                inbox.recv().await,
                Ok(HostMessage::Action(HostAction::OpenSystemSettings(key))) if key == "microphone"
            ));
        })
        .await
        .unwrap();
    }
}
