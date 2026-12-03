//! One bounded shutdown path for CLI, signals and tray actions. Never finalize audio.
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;
use tokio::sync::Notify;

#[derive(Default)]
pub(super) struct Shutdown {
    requested: AtomicBool,
    wake: Notify,
}
impl Shutdown {
    pub fn is_requested(&self) -> bool {
        self.requested.load(Ordering::Acquire)
    }
    pub fn request(&self) -> bool {
        let first = !self.requested.swap(true, Ordering::AcqRel);
        if first {
            self.wake.notify_one();
        }
        first
    }
    async fn wait(&self) {
        loop {
            let notified = self.wake.notified();
            if self.is_requested() {
                return;
            }
            notified.await;
        }
    }
}

pub(super) struct Signals {
    term: tokio::signal::unix::Signal,
    interrupt: tokio::signal::unix::Signal,
    hangup: tokio::signal::unix::Signal,
}
impl Signals {
    /// Register before publishing readiness; requires an entered Tokio runtime.
    pub fn install() -> std::io::Result<Self> {
        use tokio::signal::unix::{signal, SignalKind};
        Ok(Self {
            term: signal(SignalKind::terminate())?,
            interrupt: signal(SignalKind::interrupt())?,
            hangup: signal(SignalKind::hangup())?,
        })
    }
}

pub(super) async fn wait_and_shutdown(host: Arc<crate::Host>, signals: Option<Signals>) -> bool {
    let signals_ready = signals.is_some();
    match signals {
        Some(Signals {
            mut term,
            mut interrupt,
            mut hangup,
        }) => {
            tokio::select! {
                _ = host.shutdown.wait() => {},
                _ = term.recv() => {},
                _ = interrupt.recv() => {},
                _ = hangup.recv() => {},
            }
        }
        _ => {
            log::error!(
                "[linux-web] could not install lifecycle signal handlers; shutting down safely"
            );
        }
    }
    host.shutdown.request();
    // Revoke accessibility leases before awaiting any potentially slow backend
    // cleanup. Shutdown is cancellation, not stop/transcribe/insert.
    host.text_access.disable();
    let _ = host
        .host_events
        .send(("tray:command".into(), "\"quit\"".into()));
    let cleanup = async {
        if let Some(backend) = host.backend.as_ref() {
            // Core owns microphone, processing jobs, remote input and sync
            // cancellation; use its shutdown lifecycle rather than finalize.
            backend.shutdown().await.map_err(|_| ())?;
        }
        let cleanup_host = host.clone();
        tokio::task::spawn_blocking(move || {
            crate::hotkeys::stop_monitor(&cleanup_host.mic_monitor);
            cleanup_host.global_shortcuts.disable();
            openless_linux_host::play_cue_stop();
        })
        .await
        .map_err(|_| ())?;
        Ok::<(), ()>(())
    };
    match tokio::time::timeout(Duration::from_secs(10), cleanup).await {
        Ok(Ok(())) => {
            log::info!("[linux-web] graceful shutdown completed (shutdown did not finalize recording)");
            signals_ready
        }
        _ => {
            log::error!("[linux-web] shutdown cleanup failed or exceeded 10 seconds; exiting without committing or replaying audio");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shutdown_is_idempotent_and_retains_an_early_request() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let shutdown = Shutdown::default();
        assert!(!shutdown.is_requested());
        assert!(shutdown.request());
        assert!(!shutdown.request());
        runtime.block_on(async {
            tokio::time::timeout(Duration::from_millis(100), shutdown.wait())
                .await
                .unwrap();
        });
    }
    #[test]
    fn request_wakes_the_existing_waiter() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let shutdown = Arc::new(Shutdown::default());
            let waiting = shutdown.clone();
            let task = tokio::spawn(async move {
                waiting.wait().await;
            });
            tokio::task::yield_now().await;
            shutdown.request();
            tokio::time::timeout(Duration::from_millis(100), task)
                .await
                .unwrap()
                .unwrap();
        });
    }
}
