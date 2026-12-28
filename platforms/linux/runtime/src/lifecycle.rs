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
            self.wake.notify_waiters();
        }
        first
    }
    pub(super) async fn notify_desktop(
        &self,
        events: tokio::sync::mpsc::Sender<crate::DesktopEvent>,
    ) {
        self.wait().await;
        // A closed receiver means the UI already exited.
        let _ = events.send(crate::DesktopEvent::Quit).await;
    }

    async fn wait(&self) {
        loop {
            let notified = self.wake.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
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
                "[linux] could not install lifecycle signal handlers; shutting down safely"
            );
        }
    }
    host.shutdown.request();
    host.text_access.disable();
    openless_linux_host::remote_desktop::suspend();
    openless_linux_host::sandbox_secret::lock();
    openless_linux_host::ibus::disable();
    if let Some(ask) = &host.ask {
        ask.revoke();
    }
    let cleanup = async {
        if let Some(backend) = host.backend.as_ref() {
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
            log::info!("[linux] graceful shutdown completed (shutdown did not finalize recording)");
            signals_ready
        }
        _ => {
            log::error!("[linux] shutdown cleanup failed or exceeded 10 seconds; exiting without committing or replaying audio");
            false
        }
    }
}

pub(super) async fn wait_for_initial_login(
    probe: tokio::sync::oneshot::Receiver<()>,
    shutdown: &Shutdown,
) -> bool {
    if shutdown.is_requested() {
        return false;
    }
    tokio::select! {
        _ = probe => !shutdown.is_requested(),
        _ = shutdown.wait() => false,
    }
}

pub(super) fn watch_login(host: Arc<crate::Host>) -> tokio::sync::oneshot::Receiver<()> {
    use openless_linux_host::session_lifecycle as login;
    let headless = host.headless;
    login::fence_capture(true);
    let resumed = Arc::new(Notify::new());
    if let (true, Some(backend), Some(runtime)) = (headless, &host.backend, &host.runtime) {
        runtime.spawn(crate::headless_sync::run(backend.clone(), resumed.clone()));
    }
    let (ready, initial) = std::sync::mpsc::sync_channel(1);
    let (probe_tx, probe_rx) = tokio::sync::oneshot::channel();
    let mut probe_tx = Some(probe_tx);
    let started = std::thread::Builder::new()
        .name("openless-login1".into())
        .spawn(move || {
            use openless_linux_host::session_lifecycle::{
                self as login, SessionEvent, SessionState,
            };
            let mut state = SessionState::pending(!host.headless);
            let text_grant = host
                .backend
                .as_ref()
                .filter(|_| !host.headless)
                .map(|backend| crate::input_adapter_marker(backend, "text-access"));
            let stop = Arc::new(AtomicBool::new(false));
            let sequence = Arc::new(std::sync::atomic::AtomicU64::new(0));
            let mut apply = |event| {
                let generation = sequence.fetch_add(1, Ordering::AcqRel) + 1;
                let was_blocked = state.blocked();
                let blocked = state.apply(event);
                login::fence_capture(blocked);
                if blocked {
                    host.text_access.disable();
                    openless_linux_host::remote_desktop::suspend();
                    let wallet = openless_linux_host::sandbox_secret::begin_lock();
                    let ask = host.ask.clone();
                    if let Some(ask) = &ask {
                        ask.revoke_fast();
                    }
                    let meter = host
                        .mic_monitor
                        .try_lock()
                        .ok()
                        .and_then(|mut slot| slot.take());
                    host.selection_preview_pending
                        .store(false, Ordering::Release);
                    if let Some(runtime) = &host.runtime {
                        if let Some(backend) = host.backend.clone() {
                            runtime.block_on(host.voice_edit.revoke(&backend));
                            let recording = backend.snapshot().dictation.session_id;
                            let current = sequence.clone();
                            runtime.spawn(async move {
                                if let Some(id) = recording {
                                    let _ = backend.cancel_dictation(Some(id)).await;
                                }
                                if current.load(Ordering::Acquire) == generation {
                                    if let Ok(snapshot) = backend.services().selection_voice.snapshot().await {
                                        if let Some(id) = snapshot.session_id.filter(|_| current.load(Ordering::Acquire) == generation) {
                                            let _ = backend.services().selection_voice.cancel(Some(id)).await;
                                        }
                                    }
                                    if let Ok(snapshot) = backend.services().qa.snapshot().await {
                                        if snapshot.panel_open
                                            && current.load(Ordering::Acquire) == generation
                                        {
                                            match snapshot.session_id {
                                                Some(id) => {
                                                    let _ = backend
                                                        .services()
                                                        .qa
                                                        .dismiss_session(id)
                                                        .await;
                                                }
                                                None => {
                                                    let _ = backend.services().qa.dismiss().await;
                                                }
                                            }
                                        }
                                    }
                                    if let Ok(snapshot) =
                                        backend.services().selection.snapshot().await
                                    {
                                        if current.load(Ordering::Acquire) == generation {
                                            if let Some(id) = snapshot.session_id {
                                                let _ = backend
                                                    .services()
                                                    .selection
                                                    .cancel(Some(id))
                                                    .await;
                                            }
                                        }
                                    }
                                }
                            });
                        }
                        runtime.spawn_blocking(move || {
                            drop(meter);
                            wallet.finish();
                            if let Some(ask) = ask {
                                ask.finish_revoke();
                            }
                        });
                    }
                } else if was_blocked && !host.shutdown.is_requested() {
                    if headless {
                        resumed.notify_one();
                    }
                    if let Some(runtime) = &host.runtime {
                        // Startup and unlock share the same persisted opt-in. A
                        // successful login probe alone never authorizes AT-SPI.
                        if let Some(marker) = text_grant.clone() {
                            let access = host.text_access.clone();
                            let shutdown = host.shutdown.clone();
                            runtime.spawn_blocking(move || {
                                let authorized = || {
                                    !shutdown.is_requested()
                                        && !login::capture_blocked()
                                        && marker.is_file()
                                };
                                if authorized() && access.enable().is_ok() && !authorized() {
                                    access.disable();
                                }
                            });
                        }
                        if let Some(backend) = host.backend.as_ref() {
                            backend.event_publisher().publish(
                                None,
                                openless_core::BackendEventKind::MicrophoneDevicesChanged,
                            );
                        }
                    }
                }
                let _ = ready.try_send(());
                if let Some(tx) = probe_tx.take() {
                    let _ = tx.send(());
                }
                if blocked {
                    let _ = host
                        .host_events
                        .try_send(crate::DesktopEvent::HideVoiceEdit);
                }
            };
            if let Err(error) = login::watch_with_sleep_delay(&mut apply, stop, !host.headless) {
                apply(SessionEvent::Lost);
                log::warn!("[login1] lifecycle observer unavailable: {error}");
            }
        });
    if let Err(error) = started {
        login::fence_capture(true);
        log::warn!("[login1] could not start observer; capture remains fenced: {error}");
    } else if !headless && initial.recv_timeout(Duration::from_secs(8)).is_err() {
        log::warn!("[login1] initial probe delayed; capture remains fenced until it completes");
    }
    probe_rx
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_event_queue_cannot_drop_a_shutdown_request() {
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let shutdown = Shutdown::default();
            let (send, mut receive) = tokio::sync::mpsc::channel(1);
            send.try_send(crate::DesktopEvent::UsageChanged).unwrap();
            shutdown.request();
            let quit = shutdown.notify_desktop(send);
            tokio::pin!(quit);
            tokio::select! {
                biased;
                _ = &mut quit => panic!("quit must wait for capacity"),
                _ = std::future::ready(()) => {}
            }
            assert!(matches!(
                receive.recv().await,
                Some(crate::DesktopEvent::UsageChanged)
            ));
            quit.await;
            assert!(matches!(
                receive.recv().await,
                Some(crate::DesktopEvent::Quit)
            ));
        });
    }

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
    #[test]
    fn request_wakes_all_waiters() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let shutdown = Arc::new(Shutdown::default());
            let first_waiter = shutdown.clone();
            let second_waiter = shutdown.clone();
            let first = tokio::spawn(async move {
                first_waiter.wait().await;
            });
            let second = tokio::spawn(async move {
                second_waiter.wait().await;
            });
            tokio::task::yield_now().await;
            shutdown.request();
            tokio::time::timeout(Duration::from_millis(100), async {
                first.await.unwrap();
                second.await.unwrap();
            })
            .await
            .unwrap();
        });
    }
    #[test]
    fn initial_login_wait_completes_on_probe_drop_or_shutdown() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let shutdown = Arc::new(Shutdown::default());
            let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
            let _ = ready_tx.send(());
            assert!(wait_for_initial_login(ready_rx, &shutdown).await);

            let (dropped_tx, dropped_rx) = tokio::sync::oneshot::channel::<()>();
            drop(dropped_tx);
            assert!(wait_for_initial_login(dropped_rx, &shutdown).await);

            let (_pending_tx, pending_rx) = tokio::sync::oneshot::channel::<()>();
            let waiting = shutdown.clone();
            let task = tokio::spawn(async move {
                wait_for_initial_login(pending_rx, &waiting).await
            });
            tokio::task::yield_now().await;
            shutdown.request();
            let continued = tokio::time::timeout(Duration::from_millis(100), task)
                .await
                .unwrap()
                .unwrap();
            assert!(!continued);

            let (late_tx, late_rx) = tokio::sync::oneshot::channel();
            let _ = late_tx.send(());
            assert!(!wait_for_initial_login(late_rx, &shutdown).await);
        });
    }
}
