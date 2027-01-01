//! Shared supervisor-backed client used by Linux and Windows Sherpa runtimes.

use super::{
    OnlineStreamMode, SherpaModelFamily, WorkerProgress, WorkerReply, WorkerRequest, MAX_PCM_BYTES,
};
use anyhow::anyhow;
use openless_asr_supervisor::{LocalAsrSupervisor, WorkerError};
use parking_lot::Mutex;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex as AsyncMutex;

pub const SHERPA_BACKEND_NAME: &str = "sherpa";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedModelSpec {
    pub data_dir: PathBuf,
    pub model_id: String,
    pub family: SherpaModelFamily,
    pub model_dir: PathBuf,
}

#[derive(Debug)]
pub enum ClientError {
    Worker(WorkerError),
    Protocol(anyhow::Error),
}

impl ClientError {
    /// Returns `true` when the request timed out or the worker process exited unexpectedly.
    pub fn is_process_failure(&self) -> bool {
        matches!(self, Self::Worker(error) if error.is_process_failure())
    }
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Worker(error) => write!(f, "{error}"),
            Self::Protocol(error) => write!(f, "{error:#}"),
        }
    }
}

impl std::error::Error for ClientError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Worker(error) => Some(error),
            Self::Protocol(error) => Some(error.as_ref()),
        }
    }
}

impl From<WorkerError> for ClientError {
    fn from(error: WorkerError) -> Self {
        Self::Worker(error)
    }
}

/// Clears cached loaded-model state if an in-flight supervisor call future is
/// dropped (cancelled), because `LocalAsrSupervisor` kills the worker process on
/// future cancellation.
struct ClearLoadedOnCancel<'a> {
    loaded: &'a Mutex<Option<LoadedModelSpec>>,
    completed: bool,
}

impl Drop for ClearLoadedOnCancel<'_> {
    fn drop(&mut self) {
        if !self.completed {
            *self.loaded.lock() = None;
        }
    }
}

/// Serialized client wrapper around a single [`LocalAsrSupervisor`] instance.
///
/// Cloning shares the underlying worker process, serialization mutex, and cached
/// loaded-model state. Separate clients own independent worker processes.
#[derive(Clone)]
pub struct SherpaWorkerClient {
    supervisor: LocalAsrSupervisor,
    serial: Arc<AsyncMutex<()>>,
    loaded: Arc<Mutex<Option<LoadedModelSpec>>>,
}

impl Default for SherpaWorkerClient {
    fn default() -> Self {
        Self::new()
    }
}

impl SherpaWorkerClient {
    pub fn new() -> Self {
        Self::from_supervisor(LocalAsrSupervisor::new(SHERPA_BACKEND_NAME))
    }

    pub fn from_supervisor(supervisor: LocalAsrSupervisor) -> Self {
        Self {
            supervisor,
            serial: Arc::new(AsyncMutex::new(())),
            loaded: Arc::new(Mutex::new(None)),
        }
    }

    pub fn is_running(&self) -> bool {
        self.supervisor.is_running()
    }

    /// Synchronously stops the worker process (reclaimed in the background by
    /// `LocalAsrSupervisor`) and clears cached loaded-model state.
    pub fn stop(&self) {
        *self.loaded.lock() = None;
        self.supervisor.stop();
    }

    /// Returns the currently loaded model spec only if the worker process is live.
    pub fn loaded_spec(&self) -> Option<LoadedModelSpec> {
        if !self.supervisor.is_running() {
            *self.loaded.lock() = None;
            return None;
        }
        self.loaded.lock().clone()
    }

    /// Returns the currently loaded model id only if the worker process is live.
    pub fn loaded_model_id(&self) -> Option<String> {
        self.loaded_spec().map(|spec| spec.model_id)
    }

    pub fn is_loaded_for(&self, spec: &LoadedModelSpec) -> bool {
        self.loaded_spec().as_ref() == Some(spec)
    }

    /// Loads `spec` inside the worker process, reusing the live recognizer when
    /// the exact same model spec is already loaded.
    pub async fn load(
        &self,
        spec: LoadedModelSpec,
        timeout: Duration,
    ) -> Result<bool, ClientError> {
        let _serial = self.serial.lock().await;
        if self.supervisor.is_running() && self.loaded.lock().as_ref() == Some(&spec) {
            return Ok(true);
        }
        let request = WorkerRequest::Load {
            data_dir: spec.data_dir.clone(),
            model_id: spec.model_id.clone(),
            family: spec.family,
            model_dir: spec.model_dir.clone(),
        };
        // Clear cached spec before switching models; if Load fails after dropping
        // the old recognizer, we must not report the previous model as loaded.
        *self.loaded.lock() = None;
        let reply = self.call_locked(&request, &[], timeout).await?;
        match reply {
            WorkerReply::Loaded { reused, .. } => {
                *self.loaded.lock() = Some(spec);
                Ok(reused)
            }
            other => Err(ClientError::Protocol(anyhow!(
                "unexpected Sherpa worker reply for load: {other:?}"
            ))),
        }
    }

    pub async fn offline_decode(
        &self,
        model_id: &str,
        pcm: &[u8],
        language_hint: Option<&str>,
        options: &[(String, String)],
        timeout: Duration,
    ) -> Result<String, ClientError> {
        if pcm.len() > MAX_PCM_BYTES {
            return Err(ClientError::Protocol(anyhow!(
                "PCM chunk exceeds 128 MiB worker limit ({} bytes)",
                pcm.len()
            )));
        }
        let _serial = self.serial.lock().await;
        let request = WorkerRequest::OfflineDecode {
            model_id: model_id.to_string(),
            language_hint: language_hint.map(str::to_string),
            options: options.to_vec(),
        };
        let reply = self.call_locked(&request, pcm, timeout).await?;
        match reply {
            WorkerReply::Transcript { text } => Ok(text),
            other => Err(ClientError::Protocol(anyhow!(
                "unexpected Sherpa worker reply for offline_decode: {other:?}"
            ))),
        }
    }

    pub async fn online_decode_oneshot(
        &self,
        model_id: &str,
        pcm: &[u8],
        tail_samples: Option<usize>,
        timeout: Duration,
    ) -> Result<String, ClientError> {
        if pcm.len() > MAX_PCM_BYTES {
            return Err(ClientError::Protocol(anyhow!(
                "PCM payload exceeds 128 MiB worker limit ({} bytes)",
                pcm.len()
            )));
        }
        let _serial = self.serial.lock().await;
        let request = WorkerRequest::OnlineDecodeOneshot {
            model_id: model_id.to_string(),
            tail_samples,
        };
        let reply = self.call_locked(&request, pcm, timeout).await?;
        match reply {
            WorkerReply::Transcript { text } => Ok(text),
            other => Err(ClientError::Protocol(anyhow!(
                "unexpected Sherpa worker reply for online_decode_oneshot: {other:?}"
            ))),
        }
    }

    pub async fn online_open(
        &self,
        model_id: &str,
        mode: OnlineStreamMode,
        tail_samples: usize,
        options: &[(String, String)],
        timeout: Duration,
    ) -> Result<u64, ClientError> {
        let _serial = self.serial.lock().await;
        let request = WorkerRequest::OnlineOpen {
            model_id: model_id.to_string(),
            mode,
            tail_samples,
            options: options.to_vec(),
        };
        let reply = self.call_locked(&request, &[], timeout).await?;
        match reply {
            WorkerReply::OnlineOpened { session_id } => Ok(session_id),
            other => Err(ClientError::Protocol(anyhow!(
                "unexpected Sherpa worker reply for online_open: {other:?}"
            ))),
        }
    }

    pub async fn online_accept(
        &self,
        session_id: u64,
        pcm: &[u8],
        timeout: Duration,
        mut on_progress: impl FnMut(WorkerProgress) + Send,
    ) -> Result<(String, bool), ClientError> {
        if pcm.len() > MAX_PCM_BYTES {
            return Err(ClientError::Protocol(anyhow!(
                "Online PCM chunk exceeds 128 MiB worker limit ({} bytes)",
                pcm.len()
            )));
        }
        let _serial = self.serial.lock().await;
        let request = WorkerRequest::OnlineAccept { session_id };
        let reply = self
            .call_with_progress_locked(&request, pcm, timeout, |value| {
                if let Ok(event) = serde_json::from_value::<WorkerProgress>(value) {
                    on_progress(event);
                }
            })
            .await?;
        match reply {
            WorkerReply::OnlineUpdated {
                final_text,
                endpoint,
            } => Ok((final_text, endpoint)),
            other => Err(ClientError::Protocol(anyhow!(
                "unexpected Sherpa worker reply for online_accept: {other:?}"
            ))),
        }
    }

    pub async fn online_flush_segment(
        &self,
        session_id: u64,
        timeout: Duration,
        mut on_progress: impl FnMut(WorkerProgress) + Send,
    ) -> Result<String, ClientError> {
        let _serial = self.serial.lock().await;
        let request = WorkerRequest::OnlineFlushSegment { session_id };
        let reply = self
            .call_with_progress_locked(&request, &[], timeout, |value| {
                if let Ok(event) = serde_json::from_value::<WorkerProgress>(value) {
                    on_progress(event);
                }
            })
            .await?;
        match reply {
            WorkerReply::OnlineUpdated { final_text, .. } => Ok(final_text),
            other => Err(ClientError::Protocol(anyhow!(
                "unexpected Sherpa worker reply for online_flush_segment: {other:?}"
            ))),
        }
    }

    pub async fn online_finish(
        &self,
        session_id: u64,
        timeout: Duration,
        mut on_progress: impl FnMut(WorkerProgress) + Send,
    ) -> Result<String, ClientError> {
        let _serial = self.serial.lock().await;
        let request = WorkerRequest::OnlineFinish { session_id };
        let reply = self
            .call_with_progress_locked(&request, &[], timeout, |value| {
                if let Ok(event) = serde_json::from_value::<WorkerProgress>(value) {
                    on_progress(event);
                }
            })
            .await?;
        match reply {
            WorkerReply::Transcript { text } => Ok(text),
            other => Err(ClientError::Protocol(anyhow!(
                "unexpected Sherpa worker reply for online_finish: {other:?}"
            ))),
        }
    }

    /// Closes an online stream session if the worker process is currently live.
    /// Never spawns a new worker process just to close a dead session.
    pub async fn online_close(
        &self,
        session_id: u64,
        timeout: Duration,
    ) -> Result<(), ClientError> {
        if !self.supervisor.is_running() {
            return Ok(());
        }
        let _serial = self.serial.lock().await;
        if !self.supervisor.is_running() {
            return Ok(());
        }
        let request = WorkerRequest::OnlineClose { session_id };
        let reply = self.call_locked(&request, &[], timeout).await?;
        match reply {
            WorkerReply::OnlineClosed => Ok(()),
            other => Err(ClientError::Protocol(anyhow!(
                "unexpected Sherpa worker reply for online_close: {other:?}"
            ))),
        }
    }

    pub async fn online_set_option(
        &self,
        session_id: u64,
        key: &str,
        value: &str,
        timeout: Duration,
    ) -> Result<(), ClientError> {
        let _serial = self.serial.lock().await;
        let request = WorkerRequest::OnlineSetOption {
            session_id,
            key: key.to_string(),
            value: value.to_string(),
        };
        let reply = self.call_locked(&request, &[], timeout).await?;
        match reply {
            WorkerReply::OptionSet => Ok(()),
            other => Err(ClientError::Protocol(anyhow!(
                "unexpected Sherpa worker reply for online_set_option: {other:?}"
            ))),
        }
    }

    pub async fn online_has_option(
        &self,
        session_id: u64,
        key: &str,
        timeout: Duration,
    ) -> Result<bool, ClientError> {
        let _serial = self.serial.lock().await;
        let request = WorkerRequest::OnlineHasOption {
            session_id,
            key: key.to_string(),
        };
        let reply = self.call_locked(&request, &[], timeout).await?;
        match reply {
            WorkerReply::OptionValue { present } => Ok(present),
            other => Err(ClientError::Protocol(anyhow!(
                "unexpected Sherpa worker reply for online_has_option: {other:?}"
            ))),
        }
    }

    async fn call_locked(
        &self,
        request: &WorkerRequest,
        pcm: &[u8],
        timeout: Duration,
    ) -> Result<WorkerReply, ClientError> {
        self.call_with_progress_locked(request, pcm, timeout, |_| {})
            .await
    }

    async fn call_with_progress_locked(
        &self,
        request: &WorkerRequest,
        pcm: &[u8],
        timeout: Duration,
        progress: impl FnMut(serde_json::Value) + Send,
    ) -> Result<WorkerReply, ClientError> {
        let mut cancel_guard = ClearLoadedOnCancel {
            loaded: &self.loaded,
            completed: false,
        };
        let result: Result<WorkerReply, WorkerError> = self
            .supervisor
            .call_with_progress(request, pcm, timeout, progress)
            .await;
        cancel_guard.completed = true;
        match result {
            Ok(reply) => Ok(reply),
            Err(error) => {
                if error.is_process_failure() || !self.supervisor.is_running() {
                    *self.loaded.lock() = None;
                }
                Err(ClientError::Worker(error))
            }
        }
    }
}
