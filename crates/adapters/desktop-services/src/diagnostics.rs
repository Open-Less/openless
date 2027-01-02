use openless_dictation_contract::{ForegroundContext, HostDocument, HostError};
use openless_lifecycle_contract::{Diagnostic, DiagnosticResult, PlatformError};
use openless_values::BoxFuture;
use std::{
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

pub struct Diagnostics {
    isolated: bool,
    document: Arc<dyn HostDocument>,
    foreground: Arc<dyn ForegroundContext>,
    retry_hotkeys: Option<Box<dyn Fn() -> bool + Send + Sync>>,
    start: Instant,
    storage: OnceLock<u64>,
    core: OnceLock<u64>,
    window: OnceLock<u64>,
    frame: OnceLock<u64>,
}

impl Diagnostics {
    pub fn new<D: HostDocument + ForegroundContext + 'static>(
        isolated: bool,
        document: Arc<D>,
    ) -> Self {
        Self {
            isolated,
            document: document.clone(),
            foreground: document,
            retry_hotkeys: None,
            start: Instant::now(),
            storage: OnceLock::new(),
            core: OnceLock::new(),
            window: OnceLock::new(),
            frame: OnceLock::new(),
        }
    }
    pub fn with_hotkey_retry(mut self, retry: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        self.retry_hotkeys = Some(Box::new(retry));
        self
    }
    fn record(&self, slot: &OnceLock<u64>) {
        slot.get_or_init(|| self.start.elapsed().as_millis() as u64);
    }
    pub fn storage_ready(&self) {
        self.record(&self.storage);
    }
    pub fn core_ready(&self) {
        self.record(&self.core);
    }
    pub fn window_ready(&self) {
        self.record(&self.window);
    }
    pub fn first_frame(&self) {
        self.record(&self.frame);
    }
    pub fn report(&self) -> Vec<u8> {
        serde_json::json!({
            "version":env!("CARGO_PKG_VERSION"),"platform":std::env::consts::OS,"arch":std::env::consts::ARCH,
            "storage_ms":self.storage.get(),"core_ms":self.core.get(),
            "window_ms":self.window.get(),"first_frame_ms":self.frame.get(),
        }).to_string().into_bytes()
    }
}

impl openless_lifecycle_contract::Diagnostics for Diagnostics {
    fn diagnose(&self, q: Diagnostic) -> BoxFuture<'_, Result<DiagnosticResult, PlatformError>> {
        use PlatformError::*;
        Box::pin(async move {
            match q {
                Diagnostic::Startup => Ok(DiagnosticResult::Startup {
                    core_ms: *self.core.get().ok_or(Unavailable)?,
                    storage_ms: *self.storage.get().ok_or(Unavailable)?,
                    window_ms: *self.window.get().ok_or(Unavailable)?,
                    first_frame_ms: *self.frame.get().ok_or(Unavailable)?,
                }),
                Diagnostic::Hotwords => Err(Unsupported),
                Diagnostic::RetryHotkeys => self
                    .retry_hotkeys
                    .as_ref()
                    .is_some_and(|retry| !self.isolated && retry())
                    .then_some(DiagnosticResult::HotkeysReady)
                    .ok_or(Unavailable),
                Diagnostic::Network if !self.isolated => {
                    let start = Instant::now();
                    reqwest::Client::new()
                        .head("https://dl.aeoform.com/")
                        .timeout(Duration::from_secs(6))
                        .send()
                        .await
                        .map_err(|_| Unavailable)?;
                    Ok(DiagnosticResult::Network {
                        elapsed_ms: start.elapsed().as_millis() as u64,
                    })
                }
                Diagnostic::Cursor if !self.isolated => {
                    let fault = |e| {
                        if e == HostError::PermissionDenied {
                            PermissionDenied
                        } else {
                            Unavailable
                        }
                    };
                    let snapshot = self.document.selection().await.map_err(fault)?;
                    let access = self
                        .document
                        .target_access(snapshot.target)
                        .map_err(fault)?;
                    let scene = self
                        .foreground
                        .scene(snapshot.target)
                        .await
                        .map_err(fault)?;
                    let writable = self.document.writable(snapshot.target).map_err(fault)?;
                    if access.is_some_and(|allowed| !allowed()) {
                        return Err(PermissionDenied);
                    }
                    Ok(DiagnosticResult::Cursor {
                        application: scene.application,
                        selected_chars: snapshot.text.chars().count() as u64,
                        writable,
                    })
                }
                _ => Err(PermissionDenied),
            }
        })
    }
}
