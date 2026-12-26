mod dispatch;
mod ownership;
mod portal;
mod reconnect;

use self::dispatch::EventDispatcher;
use self::ownership::{AdapterSource, HotkeyRouter};
use self::portal::PortalRestore;
use self::reconnect::{AdapterConnections, DrainStatus};
use openless_core::shared_types::{ShortcutBinding, StylePackHotkey};
use openless_core::{HotkeyRuntimeTarget, HotkeyStatus, OpenLessBackend, UserPreferences};
use openless_linux_host::{LinuxDesktopSession, LinuxDiscovery, LinuxPlatformState};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CAPTURE_PARK_TIMEOUT: Duration = Duration::from_millis(100);

pub type MicMonitorSlot = Arc<Mutex<Option<openless_linux_host::MicrophoneMonitor>>>;

pub fn stop_monitor(slot: &MicMonitorSlot) {
    drop(slot.lock().unwrap().take());
}

pub(crate) struct HotkeyRuntimeDeps {
    pub(crate) headless: bool,
    pub(crate) backend: Arc<OpenLessBackend>,
    pub(crate) runtime: Arc<tokio::runtime::Runtime>,
    pub(crate) shutdown: Arc<crate::lifecycle::Shutdown>,
    pub(crate) voice_edit: Arc<crate::voice_edit::VoiceEdit>,
    pub(crate) host_events: tokio::sync::mpsc::Sender<crate::DesktopEvent>,
    pub(crate) mic_monitor: MicMonitorSlot,
    pub(crate) global: Arc<openless_linux_host::GlobalShortcuts>,
    pub(crate) discovery: LinuxDiscovery,
    pub(crate) text_access: Arc<openless_linux_host::TextAccess>,
    pub(crate) capture: Arc<crate::shortcut_capture::Control>,
}

pub(crate) struct HotkeyWorker {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    wake_task: tokio::task::JoinHandle<()>,
}

impl HotkeyWorker {
    pub(crate) fn stop(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.wake_task.abort();
        if let Some(handle) = self.thread.take() {
            handle.thread().unpark();
            let _ = handle.join();
        }
    }
}

impl Drop for HotkeyWorker {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LinuxBindingSignature {
    dictation: ShortcutBinding,
    qa: Option<ShortcutBinding>,
    quick_note: Option<ShortcutBinding>,
    selection_polish: Option<ShortcutBinding>,
    translation: ShortcutBinding,
    switch_style: Option<ShortcutBinding>,
    skip_auto_style: ShortcutBinding,
    open_app: Option<ShortcutBinding>,
    style_packs: Vec<StylePackHotkey>,
}

impl LinuxBindingSignature {
    fn from_preferences(preferences: &UserPreferences) -> Self {
        let target = HotkeyRuntimeTarget::from_preferences(
            preferences,
            &openless_linux_host::default_linux_platform_profile(),
        );
        Self {
            dictation: target.dictation,
            qa: target.qa,
            quick_note: target.quick_note,
            selection_polish: target.selection_polish,
            translation: target.translation,
            switch_style: target.switch_style,
            skip_auto_style: target.skip_auto_style,
            open_app: target.open_app,
            style_packs: target.style_packs,
        }
    }

    fn skipped_configured_methods(&self, skipped: &[&'static str]) -> Vec<String> {
        let mut labels = Vec::new();
        for &method in skipped {
            let configured = match method {
                "SetQuickNoteHotkeyRaw" => self
                    .quick_note
                    .as_ref()
                    .is_some_and(|b| !b.is_unassigned())
                    .then_some("quick_note"),
                "SetSwitchStyleHotkeyRaw" => self
                    .switch_style
                    .as_ref()
                    .is_some_and(|b| !b.is_unassigned())
                    .then_some("switch_style"),
                "SetOpenAppHotkeyRaw" => self
                    .open_app
                    .as_ref()
                    .is_some_and(|b| !b.is_unassigned())
                    .then_some("open_app"),
                "SetStylePackHotkeys" => {
                    labels.extend(
                        self.style_packs
                            .iter()
                            .filter(|pack| !pack.binding.is_unassigned())
                            .map(|pack| format!("pack:{}", pack.pack_id)),
                    );
                    None
                }
                _ => None,
            };
            if let Some(label) = configured {
                labels.push(label.to_owned());
            }
        }
        labels
    }
}

pub(crate) fn spawn(deps: HotkeyRuntimeDeps) -> Option<HotkeyWorker> {
    let dbus_available =
        std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|value| !value.is_empty());
    spawn_with_bus(deps, dbus_available)
}

fn spawn_with_bus(deps: HotkeyRuntimeDeps, dbus_available: bool) -> Option<HotkeyWorker> {
    let stop = Arc::new(AtomicBool::new(false));
    let prefs_dirty = Arc::new(AtomicBool::new(false));
    let mut pref_events = deps.backend.subscribe();
    let runtime_for_wake = Arc::clone(&deps.runtime);
    let stop_for_worker = Arc::clone(&stop);
    let prefs_dirty_for_worker = Arc::clone(&prefs_dirty);

    let thread = std::thread::Builder::new()
        .name("openless-hotkeys".into())
        .spawn(move || {
            run_hotkey_loop(
                deps,
                dbus_available,
                stop_for_worker,
                prefs_dirty_for_worker,
            );
        })
        .ok()?;

    let wake_thread = thread.thread().clone();
    let wake_dirty = Arc::clone(&prefs_dirty);
    let wake_stop = Arc::clone(&stop);
    let wake_task = runtime_for_wake.spawn(async move {
        loop {
            match pref_events.recv().await {
                Ok(event) => match event.kind {
                    openless_core::BackendEventKind::PreferencesChanged(_)
                    | openless_core::BackendEventKind::CloudSyncRestoreCompleted(_) => {
                        wake_dirty.store(true, Ordering::Release);
                        wake_thread.unpark();
                    }
                    openless_core::BackendEventKind::DictationStateChanged(_)
                    | openless_core::BackendEventKind::DictationJobsChanged(_) => {
                        wake_thread.unpark();
                    }
                    openless_core::BackendEventKind::BackendStopping => {
                        wake_stop.store(true, Ordering::Release);
                        wake_thread.unpark();
                        break;
                    }
                    _ => {}
                },
                Err(openless_core::EventRecvError::Lagged(_)) => {
                    wake_dirty.store(true, Ordering::Release);
                    wake_thread.unpark();
                }
                Err(openless_core::EventRecvError::Empty) => continue,
                Err(openless_core::EventRecvError::Closed) => {
                    wake_thread.unpark();
                    break;
                }
            }
        }
    });

    Some(HotkeyWorker {
        stop,
        thread: Some(thread),
        wake_task,
    })
}

fn run_hotkey_loop(
    deps: HotkeyRuntimeDeps,
    dbus_available: bool,
    stop: Arc<AtomicBool>,
    prefs_dirty: Arc<AtomicBool>,
) {
    let requests = deps.capture.attach();
    deps.global.set_waker(std::thread::current());

    let session = if deps.headless {
        LinuxDesktopSession::Headless
    } else {
        LinuxDesktopSession::detect()
    };
    let can_use_x11 = !deps.headless && session == LinuxDesktopSession::X11;
    let portal_marker = crate::input_adapter_marker(&deps.backend, "global-shortcuts");

    let platform_state = LinuxPlatformState {
        headless: deps.headless,
        global_shortcuts: Some(Arc::clone(&deps.global)),
        discovery: deps.discovery.clone(),
        ..Default::default()
    };

    let mut prefs = deps.backend.get_preferences();
    let mut bindings = LinuxBindingSignature::from_preferences(&prefs);
    let mut router = HotkeyRouter::default();
    let mut dispatcher = EventDispatcher::new(&deps);
    let mut connections = AdapterConnections::start(
        dbus_available,
        can_use_x11,
        &deps.discovery,
        &deps.text_access,
    );
    let mut portal = PortalRestore::new(&deps, session, dbus_available, portal_marker, &stop);
    portal.start_if_eligible(&prefs);

    let mut lease = crate::shortcut_capture::Lease::default();
    let mut fcitx_lease = None;
    let mut capture_bindings: Option<LinuxBindingSignature> = None;
    let mut capture_portal_was_restoring = false;
    let mut last_published_status: Option<HotkeyStatus> = None;

    println!("[linux] 热键监听已启动（听写 / QA）");

    loop {
        if stop.load(Ordering::Acquire) || deps.shutdown.is_requested() {
            break;
        }
        let now = Instant::now();

        portal.poll_done();

        if prefs_dirty.swap(false, Ordering::AcqRel) {
            let next_prefs = deps.backend.get_preferences();
            let next_bindings = LinuxBindingSignature::from_preferences(&next_prefs);
            prefs = next_prefs;
            if next_bindings != bindings {
                bindings = next_bindings;
                if lease.owner().is_none() {
                    portal.on_bindings_changed(&prefs);
                    connections.sync_preferences(&prefs);
                }
            }
        }
        if lease.owner().is_none() && !deps.global.matches_preferences(&prefs) {
            let next_prefs = deps.backend.get_preferences();
            let next_bindings = LinuxBindingSignature::from_preferences(&next_prefs);
            prefs = next_prefs;
            if next_bindings != bindings {
                bindings = next_bindings;
                connections.sync_preferences(&prefs);
            }
            if !deps.global.matches_preferences(&prefs) {
                portal.on_bindings_changed(&prefs);
            }
        }

        let mut release_reply = None;
        while let Ok(request) = requests.try_recv() {
            if request.active && lease.owner().is_none() {
                let result = if deps.backend.snapshot().dictation.session_id.is_some() {
                    Err("Stop dictation before recording a shortcut".to_string())
                } else {
                    let lease_result = if connections.fcitx_has_owner() {
                        openless_linux_host::shortcut_capture_lease().map_err(|e| e.to_string())
                    } else {
                        Ok(None)
                    };
                    lease_result.and_then(|guard| {
                        let pre_capture = platform_state.hotkey_status();
                        let was_restoring = portal.cancel_for_capture();
                        deps.global
                            .suspend_for_capture()
                            .map_err(|e| e.to_string())?;
                        dispatcher.dispatch_all(router.release_all_held(Instant::now()));
                        deps.discovery.set_hotkey_capturing(true, Some(pre_capture));
                        deps.global.drain();
                        connections.sync_enter_finish(false);
                        connections.release_fcitx_and_drain();
                        connections.stop_x11_for_capture();
                        dispatcher.clear_translation_arm();
                        fcitx_lease = guard;
                        capture_bindings = Some(bindings.clone());
                        capture_portal_was_restoring = was_restoring;
                        lease.renew(request.owner)
                    })
                };
                if request.reply.send(result).is_err() && lease.release(request.owner) {
                    // The UI timed out during the native handshake. Undo the
                    // suspension now instead of keeping an unowned lease.
                    release_reply = Some(request.reply);
                    break;
                }
            } else if request.active {
                if request.reply.send(lease.renew(request.owner)).is_err()
                    && lease.release(request.owner)
                {
                    release_reply = Some(request.reply);
                    break;
                }
            } else if lease.release(request.owner) {
                release_reply = Some(request.reply);
                break;
            } else {
                let _ = request.reply.send(Ok(()));
            }
        }
        let expired = release_reply.is_none() && lease.expired();
        if let Some(owner) = lease.owner().filter(|_| expired) {
            lease.release(owner);
        }
        if release_reply.is_some() || expired {
            deps.global.drain();
            connections.release_fcitx_and_drain();
            drop(fcitx_lease.take());
            prefs = deps.backend.get_preferences();
            let next_bindings = LinuxBindingSignature::from_preferences(&prefs);
            let bindings_unchanged = capture_bindings
                .take()
                .is_some_and(|saved| saved == next_bindings);
            bindings = next_bindings;
            let was_portal_active =
                deps.global.finish_capture() || std::mem::take(&mut capture_portal_was_restoring);
            portal.resume_after_capture(was_portal_active, bindings_unchanged, &prefs);
            deps.discovery.set_hotkey_capturing(false, None);
            connections.finish_capture(!bindings_unchanged);
            if let Some(reply) = release_reply {
                let _ = reply.send(Ok(()));
            }
        }
        if lease.owner().is_some() {
            deps.global.drain();
            connections.drain_fcitx_discard();
            std::thread::park_timeout(CAPTURE_PARK_TIMEOUT);
            continue;
        }

        portal.clear_stale_reauth();
        connections.reconcile(now, &prefs, &bindings, &mut router, &mut dispatcher);

        // Settle any held dictation or translation press whose owning adapter changed.
        dispatcher.dispatch_all(router.reconcile_held(
            deps.global.has_shortcut("dictation"),
            deps.global.has_shortcut("translation"),
            connections.fcitx_active(),
            connections.x11_has_listener() && !connections.fcitx_active(),
            now,
        ));

        // Admit events only after ownership changes and any resulting
        // cancellations. Native senders tag queued input with the D-Bus owner.
        let fcitx_active = connections.fcitx_active();
        let x11_active = connections.x11_active();
        let mut dispatch = |source, event| {
            let portal_owns = deps.global.owns(&event);
            dispatcher.dispatch_all(router.route(
                source,
                event,
                portal_owns,
                fcitx_active,
                x11_active,
            ));
        };
        for event in deps.global.drain() {
            dispatch(AdapterSource::Portal, event);
        }
        if matches!(
            connections.drain_events(dispatch),
            DrainStatus::OwnerChanged
        ) {
            continue;
        }

        let desired_enter_finish =
            lease.owner().is_none() && deps.backend.dictation_enter_finish_target().is_some();
        connections.sync_enter_finish(desired_enter_finish);

        let current_status = platform_state.hotkey_status();
        if last_published_status.as_ref() != Some(&current_status) {
            last_published_status = Some(current_status.clone());
            deps.backend.event_publisher().publish(
                None,
                openless_core::BackendEventKind::HotkeyStatusChanged(current_status),
            );
        }

        if stop.load(Ordering::Acquire) || deps.shutdown.is_requested() {
            break;
        }

        std::thread::park_timeout(connections.park_timeout(Instant::now()));
    }

    // Clean teardown: settle hanging keys if backend is still active and reap every worker thread.
    if !deps.shutdown.is_requested() {
        dispatcher.dispatch_all(router.release_all_held(Instant::now()));
    }
    drop(fcitx_lease.take());
    connections.shutdown();
    portal.cancel();
    deps.discovery.set_hotkey_capturing(false, None);
    deps.discovery.set_x11_inactive();
    deps.discovery.set_fcitx5_inactive();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding(primary: &str, modifiers: &[&str]) -> ShortcutBinding {
        ShortcutBinding {
            primary: primary.to_owned(),
            modifiers: modifiers.iter().map(|tag| (*tag).to_owned()).collect(),
        }
    }

    #[test]
    fn binding_changes_and_skipped_addon_methods_only_count_configured_chords() {
        let profile = openless_linux_host::default_linux_platform_profile();
        let mut prefs = UserPreferences::default_for_profile(&profile);
        prefs.quick_note_hotkey = Some(binding("N", &["ctrl", "alt"]));
        prefs.style_pack_hotkeys.push(StylePackHotkey {
            pack_id: "code".into(),
            binding: binding("1", &["ctrl", "alt"]),
        });
        let sig = LinuxBindingSignature::from_preferences(&prefs);

        // Non-binding changes keep signature stable.
        let mut mode_toggled = prefs.clone();
        mode_toggled.hotkey.mode = openless_core::shared_types::HotkeyMode::Hold;
        mode_toggled.auto_update_check = !prefs.auto_update_check;
        assert_eq!(sig, LinuxBindingSignature::from_preferences(&mode_toggled));

        // Optional Fcitx5 skips ignore legacy SetLessComputerHotkeyRaw and unconfigured slots.
        let skipped = sig.skipped_configured_methods(&[
            "SetLessComputerHotkeyRaw",
            "SetQuickNoteHotkeyRaw",
            "SetStylePackHotkeys",
        ]);
        assert_eq!(skipped, vec!["quick_note", "pack:code"]);

        let mut minimal = prefs.clone();
        minimal.quick_note_hotkey = None;
        minimal.switch_style_hotkey = None;
        minimal.open_app_hotkey = None;
        minimal.style_pack_hotkeys.clear();
        assert!(LinuxBindingSignature::from_preferences(&minimal)
            .skipped_configured_methods(&[
                "SetLessComputerHotkeyRaw",
                "SetQuickNoteHotkeyRaw",
                "SetSwitchStyleHotkeyRaw",
                "SetOpenAppHotkeyRaw",
                "SetStylePackHotkeys",
            ])
            .is_empty());
    }

    #[test]
    fn hotkey_worker_stops_and_joins_cleanly_on_shutdown() {
        openless_adapters_storage::filesystem::install();
        let dir = tempfile::tempdir().unwrap();
        let runtime = Arc::new(tokio::runtime::Runtime::new().unwrap());
        let backend = Arc::new(
            OpenLessBackend::new(
                openless_core::BackendConfig {
                    data_dir: dir.path().to_owned(),
                    ..openless_core::BackendConfig::for_profile(
                        openless_linux_host::default_linux_platform_profile(),
                    )
                },
                openless_core::BackendDependencies::unsupported(),
            )
            .unwrap(),
        );
        let shutdown = Arc::new(crate::lifecycle::Shutdown::default());
        let (host_events, _rx) = tokio::sync::mpsc::channel(8);
        let worker = spawn_with_bus(
            HotkeyRuntimeDeps {
                text_access: Arc::default(),
                headless: true,
                backend,
                runtime,
                shutdown: Arc::clone(&shutdown),
                voice_edit: Default::default(),
                host_events,
                mic_monitor: Default::default(),
                global: Default::default(),
                discovery: Default::default(),
                capture: Default::default(),
            },
            false,
        )
        .expect("spawn hotkey worker");

        let started = Instant::now();
        shutdown.request();
        worker.stop();
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "hotkey worker should stop and join promptly on shutdown"
        );
    }
}
