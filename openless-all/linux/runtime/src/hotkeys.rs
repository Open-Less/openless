use openless_core::{DictationHotkeyEdge, OpenLessBackend};
use openless_linux_host::{Fcitx5HotkeyListener, LinuxHotkeyEvent};
use std::sync::{Arc, Mutex};

pub type MicMonitorSlot = Arc<Mutex<Option<openless_linux_host::MicrophoneMonitor>>>;

pub type LessComputerSlot =
    Arc<Mutex<Option<openless_core::LessComputerVoiceSession>>>;

struct LessComputerRecordingSink {
    runtime: tokio::runtime::Handle,
    slot: LessComputerSlot,
}

impl openless_core::RecordingControlSink for LessComputerRecordingSink {
    fn request(
        &self,
        session_id: openless_core::SessionId,
        action: openless_core::RecordingControlAction,
    ) -> Result<(), openless_core::BackendError> {
        let slot = self.slot.clone();
        self.runtime.spawn(async move {
            let session = slot.lock().unwrap().take();
            let Some(session) = session else { return };
            if session.session_id() != session_id {
                *slot.lock().unwrap() = Some(session);
                return;
            }
            match action {
                openless_core::RecordingControlAction::Stop => {
                    if let Err(error) = session.finish().await {
                        log::warn!("[less-computer] voice finish failed: {error}");
                    }
                }
                openless_core::RecordingControlAction::Cancel => {
                    let _ = session.cancel().await;
                }
            }
        });
        Ok(())
    }
}

fn dispatch_less_computer_edge(
    backend: &Arc<OpenLessBackend>,
    runtime: &Arc<tokio::runtime::Runtime>,
    slot: &LessComputerSlot,
    edge: DictationHotkeyEdge,
    mode: openless_core::LessComputerVoiceMode,
) {
    let backend = backend.clone();
    let slot = slot.clone();
    let handle = runtime.handle().clone();
    runtime.spawn(async move {
        let action = backend.dispatch_less_computer_hotkey_edge(edge);
        use openless_core::LessComputerHotkeyAction;
        match action {
            LessComputerHotkeyAction::Noop => {}
            LessComputerHotkeyAction::Start => {
                let session_id = openless_core::SessionId::new();
                let sink: Arc<dyn openless_core::RecordingControlSink> =
                    Arc::new(LessComputerRecordingSink { runtime: handle, slot: slot.clone() });
                match backend.start_less_computer_voice_with(session_id, sink, openless_core::LessComputerVoiceOptions { mode, publish_start_error: true }).await {
                    Ok(session) => { *slot.lock().unwrap() = Some(session); }
                    Err(error) => log::warn!("[less-computer] voice start failed: {error}"),
                }
            }
            LessComputerHotkeyAction::Finish => {
                let session = slot.lock().unwrap().take();
                if let Some(session) = session {
                    if let Err(error) = session.finish().await {
                        log::warn!("[less-computer] voice finish failed: {error}");
                    }
                }
            }
            LessComputerHotkeyAction::Cancel => {
                let session = slot.lock().unwrap().take();
                if let Some(session) = session {
                    let _ = session.cancel().await;
                } else {
                    let _ = backend.cancel_less_computer(None).await;
                }
            }
        }
    });
}

pub fn stop_monitor(slot: &MicMonitorSlot) {
    drop(slot.lock().unwrap().take());
}

fn dispatch_edge(
    backend: &Arc<OpenLessBackend>,
    runtime: &tokio::runtime::Runtime,
    edge: DictationHotkeyEdge,
    translation_requested: bool,
) {
    let backend = backend.clone();
    let mut task = Box::pin(async move {
        if let Err(error) = backend
            .dispatch_dictation_hotkey_edge_with_options(
                edge,
                openless_core::DictationStartOptions {
                    translation_requested,
                    ..Default::default()
                },
            )
            .await
        {
            log::warn!("[hotkey] dictation edge failed: {error}");
        }
    });
    if runtime
        .block_on(async { futures_util::poll!(&mut task) })
        .is_pending()
    {
        runtime.spawn(task);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn spawn(
    headless: bool,
    backend: Arc<OpenLessBackend>,
    runtime: Arc<tokio::runtime::Runtime>,
    voice_edit: Arc<crate::voice_edit::VoiceEdit>,
    host_events: tokio::sync::mpsc::Sender<crate::DesktopEvent>,
    mic_monitor: MicMonitorSlot,
    global: Arc<openless_linux_host::GlobalShortcuts>,
    x11_active: Arc<std::sync::atomic::AtomicBool>,
    capture: Arc<crate::shortcut_capture::Control>,
) {
    std::thread::Builder::new()
        .name("openless-hotkeys".into())
        .spawn(move || {
                let requests = capture.attach();
                let mut listener = match Fcitx5HotkeyListener::start() {
                    Ok(listener) => { listener.set_waker(std::thread::current()); Some(listener) },
                    Err(error) => { eprintln!("[linux] fcitx5 热键监听不可用：{error}"); None }
                };
                // Gate on the addon being *loaded* (its D-Bus interface is
                // present), not on the stricter `hotkeysReady` introspection
                // summary. That summary additionally demands particular
                // method/signal names in the introspection XML; when it
                // transiently disagrees, the IME was treated as not ready,
                // hotkey registration was filtered out every cycle, the
                // portal fallback took over, and its triggerless bindings
                // then suppressed the fcitx5 events — every shortcut died.
                // Registration itself tolerates older addons (optional
                // methods), so `loaded` is the correct readiness gate;
                // `hotkeysReady` remains a diagnostic in plugin_diagnostics.
                let hotkeys_ready = || openless_linux_host::fcitx5_available();
                let fcitx5_ready = listener.is_some() && hotkeys_ready();
                let mut x11_listener = openless_linux_host::X11HotkeyListener::start_if_applicable(
                    &backend.get_preferences(),
                    fcitx5_ready,
                );
                let mut next_fcitx_retry = std::time::Instant::now() + std::time::Duration::from_secs(2);
                let mut ime_active = fcitx5_ready;
                if let Some(x11) = &x11_listener {
                    x11.set_waker(std::thread::current());
                    x11_active.store(x11.is_active(), std::sync::atomic::Ordering::Release);
                    println!("[linux] X11 全局快捷键回退已连接（XGrabKey）");
                }
                // Authorizing the portal pops a system dialog; request it
                // once per fallback episode instead of re-spawning (and
                // racing `enable`'s already-in-progress error) every 2s
                // registration tick while fcitx5 stays unregistered. The
                // flag lives outside the closure so the loop can reset it
                // when fcitx5 registration succeeds again.
                let portal_requested = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                let portal_flag = portal_requested.clone();
                let portal_for_closure = Arc::clone(&global);
                let backend_for_closure = Arc::clone(&backend);
                let start_portal = move || {
                    if portal_flag.swap(true, std::sync::atomic::Ordering::AcqRel) {
                        return;
                    }
                    if std::env::var("WAYLAND_DISPLAY").ok().is_some_and(|v| !v.trim().is_empty())
                    && std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
                {

                    let portal = Arc::clone(&portal_for_closure);
                    let initial_prefs = backend_for_closure.get_preferences();
                    std::thread::Builder::new()
                        .name("openless-portal-auto".into())
                        .spawn(move || {
                            if let Err(error) = portal.enable(&initial_prefs) {
                                eprintln!("[linux] 桌面全局快捷键自动授权未完成：{error}");
                            } else {
                                println!("[linux] 桌面全局快捷键（Portal）已自动授权");
                            }
                        })
                        .ok();
                    }
                };
                // Multi-channel startup probe: arm every applicable channel
                // concurrently instead of picking one winner. fcitx5 (when
                // the addon is loaded), the portal (Wayland/D-Bus) and pure
                // X11 XGrabKey (when applicable) all stay listening;
                // `hotkey_dedupe` below drops repeat deliveries of one
                // physical press inside 120ms so concurrent channels can
                // never double-start / double-cancel dictation. Exception:
                // portal *authorization* pops a system dialog, so do not
                // request it until fcitx5 registration is actually missing
                // (the in-loop fallback below covers that case).
                if !ime_active {
                    start_portal();
                }
                global.set_waker(std::thread::current());
                println!("[linux] 热键监听已启动（听写 / QA）");
                let mut translation_at: Option<std::time::Instant> = None;
                // Cross-channel dedupe for this dispatch surface (the
                // `LinuxHost::dispatch_hotkey_event` path has its own).
                let mut hotkey_dedupe = openless_linux_host::LinuxHotkeyDeduplicator::default();
                let quick_note_gate = Arc::new(tokio::sync::Mutex::new(()));
                let less_computer_slot: LessComputerSlot = Arc::new(Mutex::new(None));
                let mut registered_owner=None;
                let mut registration_at=std::time::Instant::now();
                let mut lease = crate::shortcut_capture::Lease::default();
                let mut fcitx_lease = None;
                let mut resume_x11 = false;
                loop {
                    let prefs = backend.get_preferences();
                    let mut release = None;
                    while let Ok(request) = requests.try_recv() {
                        let result = if request.active && lease.owner().is_none() {
                            if backend.snapshot().dictation.session_id.is_some() {
                                Err("Stop dictation before recording a shortcut".to_string())
                            } else {
                                openless_linux_host::shortcut_capture_lease().map_err(|e| e.to_string()).and_then(|guard| {
                                    global.suspend_for_capture().map_err(|e| e.to_string())?;
                                    fcitx_lease = guard;
                                    resume_x11 = x11_listener.is_some();
                                    drop(x11_listener.take());
                                    x11_active.store(false, std::sync::atomic::Ordering::Release);
                                    translation_at = None;
                                    lease.renew(request.owner)
                                })
                            }
                        } else if request.active { lease.renew(request.owner) }
                        else if lease.release(request.owner) { release = Some(request.reply); break; }
                        else { Ok(()) };
                        let _ = request.reply.send(result);
                    }
                    let expired = lease.expired();
                    if expired { lease.release(lease.owner().unwrap()); }
                    if lease.owner().is_some() {
                        global.drain();
                        if let Some(listener) = &listener { listener.drain(|_| {}); }
                        std::thread::park_timeout(std::time::Duration::from_millis(100));
                        continue;
                    }
                    if release.is_some() || expired {
                        global.drain();
                        if let Some(listener) = &listener { listener.drain(|_| {}); }
                        drop(fcitx_lease.take());
                        if std::mem::take(&mut resume_x11) {
                            x11_listener = openless_linux_host::X11HotkeyListener::start_if_applicable(&prefs, ime_active);
                            if let Some(x11) = &x11_listener { x11.set_waker(std::thread::current()); }
                        }
                        if global.finish_capture() {
                            let portal = global.clone(); let next = prefs.clone();
                            std::thread::spawn(move || { if let Err(e) = portal.enable(&next) { log::warn!("Could not restore desktop shortcuts: {e}"); } });
                        }
                        if let Some(reply) = release { let _ = reply.send(Ok(())); }
                    }
                    global.check_preferences(&prefs);
                    if registration_at.elapsed()>=std::time::Duration::from_secs(2) {
                        registration_at=std::time::Instant::now();
                        let owner = listener.as_ref().and_then(|_| openless_linux_host::fcitx5_owner())
                            .filter(|_| hotkeys_ready());
                        if owner!=registered_owner {
                            registered_owner=None;
                            if owner.is_some() {
                                match openless_linux_host::LinuxSettingsRuntime::reapply_hotkeys(&prefs) {
                                    Ok(())=>registered_owner=owner,
                                    Err(error)=>log::warn!("[fcitx] deferred hotkey registration failed: {:?}",error.code),
                                }
                            }
                        }
                        ime_active = registered_owner.is_some();
                        if ime_active { portal_requested.store(false, std::sync::atomic::Ordering::Release); }
                        if x11_listener.is_none() {
                            x11_listener = openless_linux_host::X11HotkeyListener::start_if_applicable(&prefs, ime_active);
                            if let Some(x11) = &x11_listener { x11.set_waker(std::thread::current()); }
                        }
                    }
                    if listener.is_none()
                        && std::time::Instant::now() >= next_fcitx_retry
                    {
                        match Fcitx5HotkeyListener::start() {
                            Ok(new_listener) => {
                                new_listener.set_waker(std::thread::current());
                                eprintln!("[linux] fcitx5 热键监听已重新连接");
                                listener = Some(new_listener);
                                registration_at = std::time::Instant::now() - std::time::Duration::from_secs(2);
                            }
                            Err(error) => {
                                eprintln!("[linux] fcitx5 热键重连失败：{error}");
                                next_fcitx_retry = std::time::Instant::now()
                                    + std::time::Duration::from_secs(2);
                            }
                        }
                    }
                    let mut events = global.drain();
                    if let Some(x11) = &x11_listener {
                        // Concurrent channels: X11 stays armed even when
                        // fcitx5 is ready (no standby hand-off).
                        x11.set_standby(false);
                        x11.sync_preferences(&prefs);
                        x11_active.store(x11.is_active(), std::sync::atomic::Ordering::Release);
                        events.extend(x11.drain());
                    }
                    if let Some(listener) = &listener {
                        listener.drain(|event| events.push(event));
                    }
                    // Drop repeats of the same event identity delivered by
                    // a second channel within 120ms (one physical press,
                    // several listeners). Accepted events keep their
                    // original identity for downstream press-id handling.
                    let dedupe_now = std::time::Instant::now();
                    events.retain(|event| {
                        let at = match event {
                            LinuxHotkeyEvent::DictationPressed { at, .. }
                            | LinuxHotkeyEvent::DictationReleased { at, .. }
                            | LinuxHotkeyEvent::DictationCombined { at, .. }
                            | LinuxHotkeyEvent::LessComputerPressed { at, .. }
                            | LinuxHotkeyEvent::LessComputerReleased { at, .. }
                            | LinuxHotkeyEvent::LessComputerCombined { at, .. } => *at,
                            _ => dedupe_now,
                        };
                        let accepted = hotkey_dedupe.accept(event, at);
                        if !accepted {
                            log::debug!("[hotkey] dropped cross-channel duplicate within {:?}", openless_linux_host::HOTKEY_CROSS_CHANNEL_DEDUPE_WINDOW);
                        }
                        accepted
                    });
                    for event in events { match event {
                        LinuxHotkeyEvent::DictationPressed { press_id, at, .. } => {
                            stop_monitor(&mic_monitor);
                            dispatch_edge(
                                &backend,
                                &runtime,
                                DictationHotkeyEdge::Pressed { press_id, at },
                                translation_at.take().is_some_and(|armed| {
                                    at.saturating_duration_since(armed)
                                        < std::time::Duration::from_secs(1)
                                }),
                            );
                        }
                        LinuxHotkeyEvent::DictationReleased { press_id, at, .. } => dispatch_edge(
                            &backend,
                            &runtime,
                            DictationHotkeyEdge::Released { press_id, at },
                            false,
                        ),
                        LinuxHotkeyEvent::DictationCombined { press_id, at, .. } => dispatch_edge(
                            &backend,
                            &runtime,
                            DictationHotkeyEdge::Combined { press_id, at },
                            false,
                        ),
                        LinuxHotkeyEvent::SelectionPolishPressed => {
                            if voice_edit.take_arm() && backend.get_preferences().voice_edit_enabled
                            {
                                let event = match runtime.block_on(voice_edit.capture()) {
                                    Ok(()) => crate::DesktopEvent::VoiceEdit,
                                    Err(error) => crate::DesktopEvent::Action(openless_core::HostAction::Notify(error)),
                                };
                                let _ = host_events.try_send(event);
                                continue;
                            }
                            if !headless {
                                let _ = host_events.try_send(crate::DesktopEvent::SelectionPressed(std::time::Instant::now()));
                                continue;
                            }
                            let backend = Arc::clone(&backend);
                            runtime.spawn(async move {
                                match backend
                                    .services()
                                    .selection
                                    .begin_polish(openless_core::SelectionPolishRequest {
                                        selected_text: None,
                                        mode: openless_core::PolishMode::Raw,
                                        instruction: None,
                                    })
                                    .await
                                {
                                    Ok(session) => {
                                        log::info!(
                                            "[selection] polished selection session {session}"
                                        );
                                        if let Ok(snapshot) =
                                            backend.services().selection.snapshot().await
                                        {
                                            if snapshot.session_id == Some(session)
                                                && snapshot.phase
                                                    == openless_core::SelectionPhase::Preview
                                            {
                                                if let Err(error) = backend
                                                    .services()
                                                    .selection
                                                    .confirm(session, None)
                                                    .await
                                                {
                                                    log::warn!(
                                                        "[selection] headless preview auto-confirm failed: {error}"
                                                    );
                                                }
                                            }
                                        }
                                    }
                                    Err(error) => {
                                        log::warn!("[selection] polish failed: {error}");
                                    }
                                }
                            });
                        }
                        LinuxHotkeyEvent::QaPressed => {
                            let backend_qa = backend.clone();
                            runtime.spawn(async move {
                                if let Err(error) = backend_qa.dispatch_cli_intent(openless_core::CliIntent::ToggleQa).await {
                                    log::warn!("[hotkey] QA toggle failed: {error}");
                                }
                            });
                        }
                        LinuxHotkeyEvent::OpenAppPressed => {
                            let _ =
                                backend.request_host_action(openless_core::HostAction::ShowMain);
                        }
                        LinuxHotkeyEvent::SkipAutoStylePressed => {
                            if let Some(target) = backend.dictation_style_target() {
                                if let Err(error) = backend.toggle_dictation_style_for_session(target.session_id) {
                                    log::warn!("[hotkey] {error}");
                                }
                            }
                        }
                        LinuxHotkeyEvent::SwitchStylePressed => {
                            if let Err(error) = backend.activate_previous_style_pack() {
                                log::warn!("[hotkey] {error}");
                            }
                        }
                        LinuxHotkeyEvent::StylePackPressed { symbol, states } => {
                            let prefs = backend.get_preferences();
                            if let Some(binding) = prefs.style_pack_hotkeys.iter().find(|entry| {
                                openless_linux_host::shortcut_to_raw(&entry.binding).ok()
                                    == Some((symbol, states))
                            }) {
                                if let Err(error) = backend.activate_style_pack(&binding.pack_id) {
                                    log::warn!("[hotkey] {error}");
                                }
                            }
                        }
                        LinuxHotkeyEvent::QuickNotePressed => {
                            stop_monitor(&mic_monitor);
                            let backend = backend.clone();
                            let gate = quick_note_gate.clone();
                            runtime.spawn(async move {
                                let Ok(_guard) = gate.try_lock() else { return };
                                let snapshot = backend.snapshot().dictation;
                                let target = backend.dictation_output_target();
                                let result = match snapshot.session_id {
                                    Some(_) if matches!(snapshot.phase, openless_core::DictationPhase::Starting | openless_core::DictationPhase::Recording)
                                        && matches!(target, Some(openless_core::DictationOutputTarget::QuickNote | openless_core::DictationOutputTarget::Undecided)) =>
                                        backend.stop_dictation_with_options(openless_core::DictationStopOptions {
                                            quick_note: Some(true),
                                            ..Default::default()
                                        }).await.map(|_| ()),
                                    Some(_) => return,
                                    None => backend.start_dictation_with_options(openless_core::DictationStartOptions {
                                        output_target: openless_core::DictationOutputTarget::QuickNote,
                                        ..Default::default()
                                    }).await.map(|_| ()),
                                };
                                if let Err(error) = result {
                                    log::warn!("[quick note] {error}");
                                }
                            });
                        }
                        LinuxHotkeyEvent::TranslationPressed { pressed: true, .. } => {
                            if backend.snapshot().dictation.session_id.is_some() {
                                let backend = backend.clone();
                                runtime.spawn(async move {
                                    let _ =
                                        backend.update_dictation_translation_requested(true).await;
                                });
                            } else {
                                translation_at = Some(std::time::Instant::now());
                            }
                        }
                        LinuxHotkeyEvent::LessComputerPressed { press_id, at } => {
                            dispatch_less_computer_edge(&backend, &runtime, &less_computer_slot, DictationHotkeyEdge::Pressed { press_id, at }, openless_core::LessComputerVoiceMode::Submit);
                        }
                        LinuxHotkeyEvent::LessComputerReleased { press_id, at } => {
                            dispatch_less_computer_edge(&backend, &runtime, &less_computer_slot, DictationHotkeyEdge::Released { press_id, at }, openless_core::LessComputerVoiceMode::Submit);
                        }
                        LinuxHotkeyEvent::LessComputerCombined { press_id, at } => {
                            dispatch_less_computer_edge(&backend, &runtime, &less_computer_slot, DictationHotkeyEdge::Combined { press_id, at }, openless_core::LessComputerVoiceMode::Submit);
                        }
                        LinuxHotkeyEvent::LessComputerPanelPressed => {
                            let _ = backend.request_host_action(openless_core::HostAction::ShowLessComputer);
                        }
                        LinuxHotkeyEvent::LessComputerQuickPressed => {
                            dispatch_less_computer_edge(&backend, &runtime, &less_computer_slot, DictationHotkeyEdge::Pressed { press_id: openless_linux_host::next_local_press_id(), at: std::time::Instant::now() }, openless_core::LessComputerVoiceMode::Dictate);
                        }
                        LinuxHotkeyEvent::TranslationPressed { pressed: false, .. } => {}
                    }}
                    if listener.as_ref().is_some_and(|listener| listener.take_error().is_some()) {
                        eprintln!("[linux] fcitx5 热键监听断开，保留桌面快捷键服务");
                        listener = None;
                        registered_owner = None;
                        ime_active = false;
                        // Multi-channel: portal/X11 were never disabled, so
                        // there is no fallback episode to (re)start — just
                        // keep them armed while fcitx5 reconnects.
                        portal_requested.store(false, std::sync::atomic::Ordering::Release);
                        start_portal();
                        if let Some(x11) = &x11_listener { x11.set_standby(false); }
                        next_fcitx_retry = std::time::Instant::now() + std::time::Duration::from_secs(2);
                    }
                    let wake_after = if listener.is_none() {
                        next_fcitx_retry
                            .saturating_duration_since(std::time::Instant::now())
                            .min(std::time::Duration::from_millis(250))
                    } else {
                        std::time::Duration::from_millis(250)
                    };
                    std::thread::park_timeout(wake_after);
                }
        })
        .ok();
}
