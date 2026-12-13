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
    if let Some(window) = host.desktop.get() { window.stop(); }
    // Revoke accessibility leases before awaiting any potentially slow backend
    // cleanup. Shutdown is cancellation, not stop/transcribe/insert.
    host.text_access.disable();
    openless_linux_host::remote_desktop::suspend();
    openless_linux_host::sandbox_secret::lock();
    openless_linux_host::ibus::disable();
    if let Some(ask) = &host.ask {
        ask.revoke();
    }
    let _ = host
        .host_events
        .send(("tray:command".into(), "\"quit\"".into()));
    let cleanup = async {
        if let Some(backend) = host.backend.as_ref() {
            // Core owns microphone, processing jobs, remote input and sync
            // cancellation; use its shutdown lifecycle rather than finalize.
            host.voice_edit.revoke(backend).await;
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
            log::info!(
                "[linux-web] graceful shutdown completed (shutdown did not finalize recording)"
            );
            signals_ready
        }
        _ => {
            log::error!("[linux-web] shutdown cleanup failed or exceeded 10 seconds; exiting without committing or replaying audio");
            false
        }
    }
}

/// Desktop capture requires a verified login. Only a headless host can tolerate
/// proven initial service absence. Revocation applies to both on owner loss.
pub(super) fn watch_login(host: Arc<crate::Host>) {
    use openless_linux_host::session_lifecycle as login;
    // Do not publish recording readiness before the initial login1 snapshot.
    // Transport/validation failures never release this fence. Only a verified
    // Rebound, or proven service absence in headless mode, can grant admission.
    let headless = host.headless;
    login::fence_capture(true);
    let (ready, initial) = std::sync::mpsc::sync_channel(1);
    let started = std::thread::Builder::new()
        .name("openless-login1".into())
        .spawn(move || {
            use openless_linux_host::session_lifecycle::{
                self as login, SessionEvent, SessionState,
            };
            let mut state = SessionState::pending(!host.headless);
            let mut restore_access = !host.headless && !crate::desktop::isolated_qa();
            let stop = Arc::new(AtomicBool::new(false));
            let sequence=Arc::new(std::sync::atomic::AtomicU64::new(0));
            let mut apply = |event| {
                let generation=sequence.fetch_add(1,Ordering::AcqRel)+1;
                let was_blocked = state.blocked();
                let blocked = state.apply(event);
                login::fence_capture(blocked);
                if blocked {
                    if let Some(desktop) = host.desktop.get() { desktop.suspend(); }
                    restore_access |= host.text_access.status()["enabled"] == true;
                    host.text_access.disable();
                    openless_linux_host::remote_desktop::suspend();
                    let wallet=openless_linux_host::sandbox_secret::begin_lock();
                    let ask = host.ask.clone();
                    if let Some(ask) = &ask {
                        ask.desktop.hide();
                        ask.revoke_fast();
                    }
                    // Never join a possibly stuck driver or wait on a wallet
                    // commit from the login1 callback. Native close is tracked
                    // independently by CaptureGuard and the inhibitor deadline.
                    let meter=host.mic_monitor.try_lock().ok().and_then(|mut slot|slot.take());
                    host.selection_preview_pending.store(false,Ordering::Release);
                    if let Some(runtime)=&host.runtime{
                        if let Some(backend)=host.backend.clone(){
                            runtime.block_on(host.voice_edit.revoke(&backend));
                            if host.desktop.get().is_some_and(|desktop| desktop.active()) {
                                let core = backend.clone();
                                let login_sequence = sequence.clone();
                                runtime.spawn(async move {
                                    if let Ok(snapshot) = core.services().selection_voice.snapshot().await {
                                        if let Some(id) = snapshot.session_id {
                                            if login_sequence.load(Ordering::Acquire) == generation {
                                                let _ = core.services().selection_voice.cancel(Some(id)).await;
                                            }
                                        }
                                    }
                                    if login_sequence.load(Ordering::Acquire) == generation {
                                        let _ = core.services().qa.dismiss().await;
                                    }
                                });
                            }
                            let recording=backend.snapshot().dictation.session_id;let current=sequence.clone();
                            runtime.spawn(async move{
                                if let Some(id)=recording{let _=backend.cancel_dictation(Some(id)).await;}
                                if current.load(Ordering::Acquire)==generation{
                                    if let Ok(snapshot)=backend.services().selection.snapshot().await{
                                        if current.load(Ordering::Acquire)==generation{if let Some(id)=snapshot.session_id{let _=backend.services().selection.cancel(Some(id)).await;}}
                                    }
                                }
                            });
                        }
                        runtime.spawn_blocking(move||{drop(meter);wallet.finish();if let Some(ask)=ask{ask.finish_revoke();}});
                    }
                } else if was_blocked && !host.shutdown.is_requested() {
                    let access=host.text_access.clone();let probe_access=restore_access&&!host.headless && !crate::desktop::isolated_qa();restore_access=false;
                    if let Some(runtime)=&host.runtime{
                        let current=sequence.clone();
                        runtime.spawn_blocking(move||{
                            if probe_access&&current.load(Ordering::Acquire)==generation{
                                let _=access.enable();if login::capture_blocked(){access.disable();}
                            }
                        });
                        if let Some(backend)=host.backend.clone(){let events=host.host_events.clone();let current=sequence.clone();runtime.spawn(async move{
                            let count=backend.services().platform.microphone_devices().await.map(|devices|devices.len()).unwrap_or_default();
                            if current.load(Ordering::Acquire)==generation&&!login::capture_blocked(){let _=events.send(("microphone:devices-changed".into(),serde_json::json!({"count":count}).to_string()));}
                        });}
                    }
                }
                if !blocked {
                    restore_access = false;
                }
                let _ = ready.try_send(());
                let _ = host.host_events.send((
                    "system:session-state".into(),
                    serde_json::json!({"blocked":blocked,"available":!matches!(event,SessionEvent::Unavailable|SessionEvent::Lost),"recovering":matches!(event,SessionEvent::Lost)}).to_string(),
                ));
            };
            if let Err(error) = login::watch_with_sleep_delay(&mut apply, stop,!host.headless) {
                apply(SessionEvent::Lost);
                log::warn!("[login1] lifecycle observer unavailable: {error}");
            }
        });
    if let Err(error) = started {
        // No observer means no proof that recording is safe, even at startup.
        login::fence_capture(true);
        log::warn!("[login1] could not start observer; capture remains fenced: {error}");
    } else if !headless && initial.recv_timeout(Duration::from_secs(8)).is_err() {
        log::warn!("[login1] initial probe delayed; capture remains fenced until it completes");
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
