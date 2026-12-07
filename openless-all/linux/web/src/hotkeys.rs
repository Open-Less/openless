//! 全局热键：复用 fcitx5 插件的信号（与 Linux 宿主是同一套实现）。
//!
//! 约束：`Fcitx5HotkeyListener` 不是 `Send` —— 必须在它自己的线程里创建和使用，
//! 所以监听常驻一个专用线程，事件在该线程里直接派发。
use openless_core::{DictationHotkeyEdge, OpenLessBackend};
use openless_linux_host::{Fcitx5HotkeyListener, LinuxHotkeyEvent};
use std::sync::{Arc, Mutex};

pub type MicMonitorSlot = Arc<Mutex<Option<openless_linux_host::MicrophoneMonitor>>>;

pub fn stop_monitor(slot: &MicMonitorSlot) {
    drop(slot.lock().unwrap().take());
}

fn dispatch_edge(
    backend: &Arc<OpenLessBackend>,
    runtime: &tokio::runtime::Runtime,
    edge: DictationHotkeyEdge,
    translation_requested: bool,
    ask: Option<&Arc<crate::ask::AskHost>>,
) {
    if ask.is_some_and(|ask| ask.desktop.route_edge(edge,backend.get_preferences().hotkey.mode)) { return; }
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
    // Start each edge in listener order. Do not wait for native startup: a
    // release or combined edge must still be able to cancel it.
    if runtime
        .block_on(async { futures_util::poll!(&mut task) })
        .is_pending()
    {
        runtime.spawn(task);
    }
}

/// 起热键监听：快捷键 → 听写 / 语音提问。
///
/// 多 API 回退顺序：XDG GlobalShortcuts Portal（显式授权）→ 纯 X11 XGrabKey（无 Fcitx5 时自动启用）→ Fcitx5 插件。
// This composition boundary transfers the host's independent services into
// the dedicated listener thread; keep their ownership explicit.
#[allow(clippy::too_many_arguments)]
pub fn spawn_headless(
    backend: Arc<OpenLessBackend>,
    runtime: Arc<tokio::runtime::Runtime>,
    voice_edit: Arc<crate::voice_edit::VoiceEdit>,
    host_events: tokio::sync::broadcast::Sender<(String, String)>,
    mic_monitor: MicMonitorSlot,
    global: Arc<openless_linux_host::GlobalShortcuts>,
    x11_active: Arc<std::sync::atomic::AtomicBool>,
    capture: Arc<crate::shortcut_capture::Control>,
    ask: Option<Arc<crate::ask::AskHost>>,
) {
    std::thread::Builder::new()
        .name("openless-hotkeys".into())
        .spawn(move || {
                let requests = capture.attach();
                let mut listener = match Fcitx5HotkeyListener::start() {
                    Ok(listener) => { listener.set_waker(std::thread::current()); Some(listener) },
                    Err(error) => { eprintln!("[linux-web] fcitx5 热键监听不可用：{error}"); None }
                };
                let fcitx5_ready = listener.is_some() && openless_linux_host::fcitx5_available();
                let mut x11_listener = openless_linux_host::X11HotkeyListener::start_if_applicable(
                    &backend.get_preferences(),
                    fcitx5_ready,
                );
                // If X11 already owns the fallback, do not later reconnect Fcitx5
                // and deliver every physical shortcut twice. On Wayland, or when
                // Fcitx5 was the selected source at startup, a bounded retry is
                // safe and lets a restarted addon recover without restarting Core.
                let allow_fcitx_retry = x11_listener.is_none();
                if !allow_fcitx_retry {
                    // The D-Bus listener can start before the addon exists. Drop it
                    // (and join its worker) so a late Fcitx owner cannot register
                    // or dispatch the same keys while this session owns XGrabKey.
                    drop(listener.take());
                }
                let mut next_fcitx_retry = std::time::Instant::now()
                    + if listener.is_some() || !allow_fcitx_retry {
                        std::time::Duration::from_secs(365 * 24 * 60 * 60)
                    } else {
                        std::time::Duration::from_secs(2)
                    };
                if let Some(x11) = &x11_listener {
                    x11.set_waker(std::thread::current());
                    x11_active.store(x11.is_active(), std::sync::atomic::Ordering::Release);
                    println!("[linux-web] X11 全局快捷键回退已启用（XGrabKey）");
                } else if !fcitx5_ready
                    && std::env::var("WAYLAND_DISPLAY").ok().is_some_and(|v| !v.trim().is_empty())
                    && std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
                {
                    // Wayland 桌面且 Fcitx5 不可用时，后台自动申请一次 GlobalShortcuts Portal 授权，
                    // 避免用户需要自己去设置页翻找开关。
                    let portal = Arc::clone(&global);
                    let initial_prefs = backend.get_preferences();
                    std::thread::Builder::new()
                        .name("openless-portal-auto".into())
                        .spawn(move || {
                            if let Err(error) = portal.enable(&initial_prefs) {
                                eprintln!("[linux-web] 桌面全局快捷键自动授权未完成：{error}");
                            } else {
                                println!("[linux-web] 桌面全局快捷键（Portal）已自动授权");
                            }
                        })
                        .ok();
                }
                global.set_waker(std::thread::current());
                println!("[linux-web] 热键监听已启动（听写 / QA）");
                let mut translation_at: Option<std::time::Instant> = None;
                let quick_note_gate = Arc::new(tokio::sync::Mutex::new(()));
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
                            if backend.snapshot().dictation.session_id.is_some() || ask.as_ref().is_some_and(|ask| ask.desktop.capsule().is_some()) {
                                Err("Stop dictation before recording a shortcut".to_string())
                            } else {
                                openless_linux_host::shortcut_capture_lease().map_err(|e| e.to_string()).and_then(|guard| {
                                    global.suspend_for_capture().map_err(|e| e.to_string())?;
                                    fcitx_lease = guard;
                                    resume_x11 = x11_listener.is_some();
                                    drop(x11_listener.take()); // joins the X worker and releases XGrabKey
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
                        // Discard queued callbacks too: none may be replayed on close.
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
                            x11_listener = openless_linux_host::X11HotkeyListener::start_if_applicable(&prefs, false);
                            if let Some(x11) = &x11_listener { x11.set_waker(std::thread::current()); }
                        }
                        if global.finish_capture() {
                            let portal = global.clone(); let next = prefs.clone();
                            // This desktop owns its consent UI: never block the dispatch thread on it.
                            std::thread::spawn(move || { if let Err(e) = portal.enable(&next) { log::warn!("Could not restore desktop shortcuts: {e}"); } });
                        }
                        if let Some(reply) = release { let _ = reply.send(Ok(())); }
                    }
                    global.check_preferences(&prefs);
                    if listener.is_some() && registration_at.elapsed()>=std::time::Duration::from_secs(2) {
                        registration_at=std::time::Instant::now();
                        let owner=openless_linux_host::fcitx5_owner();
                        if owner!=registered_owner {
                            registered_owner=None;
                            if owner.is_some() {
                                match openless_linux_host::LinuxSettingsRuntime::reapply_hotkeys(&prefs) {
                                    Ok(())=>registered_owner=owner,
                                    Err(error)=>log::warn!("[fcitx] deferred hotkey registration failed: {:?}",error.code),
                                }
                            }
                        }
                    }
                    if allow_fcitx_retry
                        && listener.is_none()
                        && std::time::Instant::now() >= next_fcitx_retry
                    {
                        match Fcitx5HotkeyListener::start() {
                            Ok(new_listener) => {
                                new_listener.set_waker(std::thread::current());
                                eprintln!("[linux-web] fcitx5 热键监听已重新连接");
                                listener = Some(new_listener);
                                next_fcitx_retry = std::time::Instant::now()
                                    + std::time::Duration::from_secs(365 * 24 * 60 * 60);
                            }
                            Err(error) => {
                                eprintln!("[linux-web] fcitx5 热键重连失败：{error}");
                                next_fcitx_retry = std::time::Instant::now()
                                    + std::time::Duration::from_secs(2);
                            }
                        }
                    }
                    let mut events = global.drain();
                    if let Some(x11) = &x11_listener {
                        x11.sync_preferences(&prefs);
                        x11_active.store(x11.is_active(), std::sync::atomic::Ordering::Release);
                        for event in x11.drain() {
                            if !global.owns(&event) {
                                events.push(event);
                            }
                        }
                    }
                    if let Some(listener) = &listener {
                        listener.drain(|event| { if !global.owns(&event) { events.push(event); } });
                    }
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
                                ask.as_ref(),
                            );
                        }
                        LinuxHotkeyEvent::DictationReleased { press_id, at, .. } => dispatch_edge(
                            &backend,
                            &runtime,
                            DictationHotkeyEdge::Released { press_id, at },
                            false,
                            ask.as_ref(),
                        ),
                        LinuxHotkeyEvent::DictationCombined { press_id, at, .. } => dispatch_edge(
                            &backend,
                            &runtime,
                            DictationHotkeyEdge::Combined { press_id, at },
                            false,
                            ask.as_ref(),
                        ),
                        LinuxHotkeyEvent::SelectionPolishPressed => {
                            if voice_edit.take_arm() && backend.get_preferences().voice_edit_enabled
                            {
                                let event = match runtime.block_on(voice_edit.capture()) {
                                    Ok(()) => ("voice-edit:show".into(), "{}".into()),
                                    Err(error) => (
                                        "voice-edit:error".into(),
                                        serde_json::json!(error).to_string(),
                                    ),
                                };
                                let _ = host_events.send(event);
                                continue;
                            }
                            // 选区助手：读当前选区（fcitx5 surrounding/selection）→
                            // 润色 → 用 SelectionRuntimeAdapter 替换回原处。
                            // previewConfirm 需要预览确认 UI，Linux 还没有，先按直替处理。
                            let backend = Arc::clone(&backend);
                            runtime.spawn(async move {
                                let mode = backend.get_preferences().selection_polish_output_mode;
                                if mode != openless_core::SelectionPolishOutputMode::DirectReplace {
                                    log::warn!(
                                        "[selection] previewConfirm is not available on Linux yet; \
                                         applying the polished text directly"
                                    );
                                }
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
                                        )
                                    }
                                    Err(error) => {
                                        log::warn!("[selection] polish failed: {error}");
                                    }
                                }
                            });
                        }
                        LinuxHotkeyEvent::QaPressed => {
                            stop_monitor(&mic_monitor);
                            // Open/capture before Qt takes focus. Inside Ask,
                            // the same key toggles the no-insert voice owner.
                            if std::env::var("OPENLESS_QT_NATIVE_TOKEN").ok().is_some_and(|token| !token.is_empty()) {
                                if let Some(ask) = &ask { ask.hotkey(); }
                            } else {
                                // GTK has no Ask surface: retain its working QA
                                // path instead of routing to an invisible window.
                                let backend = backend.clone();
                                runtime.spawn(async move {
                                    if let Err(error) = backend.services().qa.toggle_recording().await {
                                        log::warn!("[hotkey] QA failed: {error}");
                                    }
                                });
                            }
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
                                // Match the desktop quick-note shortcut: it can
                                // redirect an in-progress capture (including a
                                // still-Starting capture) into a note, not just
                                // stop an already-labelled QuickNote session.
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
                        LinuxHotkeyEvent::TranslationPressed { pressed: false, .. } => {}
                    }}
                    if listener.as_ref().is_some_and(|listener| listener.take_error().is_some()) {
                        eprintln!("[linux-web] fcitx5 热键监听断开，保留桌面快捷键服务");
                        listener = None;
                        if allow_fcitx_retry {
                            next_fcitx_retry = std::time::Instant::now()
                                + std::time::Duration::from_secs(2);
                        }
                    }
                    // A retry deadline must wake the worker even when no native
                    // shortcut event arrives. This is deliberately bounded and
                    // does not activate Fcitx5 or change the user's IME.
                    let wake_after = if listener.is_none() && allow_fcitx_retry {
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
