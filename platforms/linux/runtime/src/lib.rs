mod desktop;
pub use desktop::{DesktopEvent, DesktopSession, Renderer};
use openless_core::HostAction;
pub use system::app_icons;
use tokio::sync::mpsc;

mod capsule;
mod commands;
mod ctl;
use commands::{control_error, dispatch, dispatch_control};
mod ask;
mod headless_sync;
mod host;
mod hotkeys;
mod lifecycle;
mod local_asr;
mod paths;
mod recording_events;
mod shortcut_capture;
mod sync_commands;
mod system;
mod voice_edit;

mod siwc_api;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

struct Host {
    headless: bool,
    shutdown: std::sync::Arc<lifecycle::Shutdown>,
    backend: Option<std::sync::Arc<openless_core::OpenLessBackend>>,
    runtime: Option<std::sync::Arc<tokio::runtime::Runtime>>,
    settings_runtime: Option<std::sync::Arc<dyn openless_core::SettingsRuntime>>,
    shortcut_recording_active: std::sync::Arc<shortcut_capture::Control>,

    host_events: mpsc::Sender<DesktopEvent>,

    selection_preview_pending: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ask: Option<std::sync::Arc<ask::AskHost>>,
    voice_edit: std::sync::Arc<voice_edit::VoiceEdit>,
    text_access: std::sync::Arc<openless_linux_host::TextAccess>,
    global_shortcuts: std::sync::Arc<openless_linux_host::GlobalShortcuts>,
    tray_active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    discovery: openless_linux_host::LinuxDiscovery,
    mic_monitor: hotkeys::MicMonitorSlot,
}

struct StderrLogger;

impl log::Log for StderrLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Info
    }
    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("[{}] {}", record.level(), record.args());
        }
    }
    fn flush(&self) {}
}

pub fn run(renderer: Option<Renderer>) {
    if let Some(engine) = openless_asr_supervisor::requested_worker() {
        std::process::exit(match engine.as_str() {
            #[cfg(feature = "local-asr")]
            "sherpa" => openless_sherpa_engine::worker::run_worker(),
            _ => 2,
        });
    }
    let args: Vec<String> = std::env::args().collect();
    // Informational commands must finish before the instance guard, DBus,
    // credential store or any input hook is opened.
    match args.get(1).map(String::as_str) {
        Some("--version" | "-V") => {
            println!("OpenLess {}", openless_linux_host::update_check::app_version());
            return;
        }
        Some("--help" | "-h") => {
            let binary = if renderer.is_some() { "openless" } else { "openless-cli" };
            println!("Usage: {binary} [--minimized | --headless | --toggle-dictation | --cancel-dictation]\n       {binary} ctl --help");
            return;
        }
        _ => {}
    }
    if args.get(1).map(String::as_str) == Some("--ask-pdf-worker") {
        std::process::exit(ask::pdf_worker());
    }
    if args
        .get(1)
        .map(String::as_str)
        .is_some_and(|arg| matches!(arg, "ctl" | "--ctl"))
    {
        std::process::exit(ctl::run_cli(&args[2..]));
    }
    let cli_headless = renderer.is_none()
        || host::headless_mode(
            &args,
            std::env::var("OPENLESS_EDITION")
                .ok()
                .as_deref()
                .or(option_env!("OPENLESS_EDITION")),
        );

    let requested_intent = openless_core::parse_cli_intent(&args);
    if requested_intent == Some(openless_core::CliIntent::ToggleQa) {
        eprintln!("OpenLess: {}", openless_core::qa_service::VOICE_QUESTIONS_UNAVAILABLE);
        std::process::exit(2);
    }

    let lpaths = match paths::LinuxPaths::current() {
        Ok(paths) => paths,
        Err(error) => {
            eprintln!("[linux] invalid XDG/HOME paths: {error}");
            std::process::exit(1);
        }
    };
    let _instance_guard = match host::claim_single_instance(&lpaths) {
        Ok(guard) => guard,
        Err(error)
            if (requested_intent.is_some() || (renderer.is_some() && !cli_headless))
                && error.kind() == std::io::ErrorKind::AddrInUse =>
        {
            if let Err(error) = ctl::forward_launch(&args) {
                eprintln!("OpenLess: {error}");
                std::process::exit(1);
            }
            return;
        }
        Err(error) => {
            eprintln!("[linux] backend ownership refused: {error}");
            std::process::exit(if error.kind() == std::io::ErrorKind::AddrInUse {
                0
            } else {
                1
            });
        }
    };
    if requested_intent == Some(openless_core::CliIntent::CancelDictation) {
        return;
    }
    initialize_logging(&lpaths);
    cleanup_legacy_reference_roots(&lpaths);
    let (sender, inbox) = mpsc::channel(256);
    let host = std::sync::Arc::new(init_host(cli_headless, &lpaths, sender));
    let startup_failed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let service_error = if cli_headless && requested_intent.is_some() {
        if host.runtime.is_none() {
            Some("runtime unavailable".to_owned())
        } else if let Some(backend) = host.backend.as_ref() {
            backend
                .ensure_runtime_ready()
                .err()
                .map(|error| error.to_string())
        } else {
            Some("backend unavailable".to_owned())
        }
    } else {
        None
    };
    let login_probe = if service_error.is_none() {
        Some(lifecycle::watch_login(host.clone()))
    } else {
        None
    };
    let lifecycle_runtime = host.runtime.clone().unwrap_or_else(|| {
        std::sync::Arc::new(tokio::runtime::Runtime::new().expect("lifecycle runtime"))
    });
    let signals = {
        let _entered = lifecycle_runtime.enter();
        lifecycle::Signals::install().ok()
    };
    let control_lease = if service_error.is_none() {
        ctl::spawn_server(host.clone())
    } else {
        None
    };
    if let Some(reason) = service_error {
        eprintln!("OpenLess: {reason}");
        startup_failed.store(true, std::sync::atomic::Ordering::Release);
        host.shutdown.request();
    } else if cli_headless && requested_intent.is_some() && control_lease.is_none() {
        eprintln!("OpenLess: control socket unavailable");
        startup_failed.store(true, std::sync::atomic::Ordering::Release);
        host.shutdown.request();
    }

    let mut hotkey_worker = None;
    if !host.shutdown.is_requested() {
        if let (Some(backend), Some(runtime)) = (host.backend.clone(), host.runtime.clone()) {
            hotkey_worker = hotkeys::spawn(hotkeys::HotkeyRuntimeDeps {
                text_access: host.text_access.clone(),
                headless: cli_headless,
                backend,
                runtime,
                shutdown: host.shutdown.clone(),
                voice_edit: host.voice_edit.clone(),
                host_events: host.host_events.clone(),
                mic_monitor: host.mic_monitor.clone(),
                global: host.global_shortcuts.clone(),
                discovery: host.discovery.clone(),
                capture: host.shortcut_recording_active.clone(),
            });
        }

        if !cli_headless {
            spawn_tray(host.clone());
        }
        static LAST_NOTIFIED_VERSION: std::sync::OnceLock<std::sync::Mutex<Option<String>>> =
            std::sync::OnceLock::new();
        if let (Some(backend), Some(runtime)) = (host.backend.clone(), host.runtime.as_ref()) {
            runtime.spawn(async move {
                if cli_headless {
                    return;
                }
                let prefs = backend.get_preferences();
                if !prefs.auto_update_check {
                    return;
                }
                let beta = if prefs.update_channel_explicit {
                    prefs.update_channel == openless_core::shared_types::UpdateChannel::Beta
                } else {
                    openless_linux_host::update_check::app_version()
                        .to_ascii_lowercase()
                        .contains("beta")
                };
                use openless_linux_host::update_check::UpdateChannel;
                if let Ok(Some(update)) = fetch_update_manifest(if beta {
                    UpdateChannel::Beta
                } else {
                    UpdateChannel::Stable
                })
                .await
                {
                    if let Some(payload) = update_notification_payload(&update) {
                        log::info!("Linux update available: {}", payload.message);
                        let mut last = LAST_NOTIFIED_VERSION
                            .get_or_init(|| std::sync::Mutex::new(None))
                            .lock()
                            .expect("update notification dedupe lock");
                        if should_notify_version(&mut last, &payload.message) {
                            backend.publish_system_notification(payload);
                        }
                    }
                }
            });
        }
        spawn_platform_watchers(&host);
    }
    if let Some(intent) = requested_intent
        .filter(|_| cli_headless && !host.shutdown.is_requested() && signals.is_some())
    {
        let host_for_intent = host.clone();
        let failed = startup_failed.clone();
        let intent_runtime = lifecycle_runtime.clone();
        if let Err(error) = std::thread::Builder::new()
            .name("openless-cli-intent".into())
            .spawn(move || {
                let needs_login = intent == openless_core::CliIntent::ToggleDictation;
                if let Some(probe) = login_probe.filter(|_| needs_login) {
                    let ready = intent_runtime.block_on(lifecycle::wait_for_initial_login(
                        probe,
                        &host_for_intent.shutdown,
                    ));
                    if !ready {
                        return;
                    }
                }
                if host_for_intent.shutdown.is_requested() {
                    return;
                }
                let reply = ctl::dispatch_launch_intent(&host_for_intent, intent);
                if reply["ok"] != true {
                    if host_for_intent.shutdown.is_requested()
                        && reply["error"] == "Backend is shutting down"
                    {
                        return;
                    }
                    let error = reply["error"]
                        .as_str()
                        .filter(|message| !message.is_empty())
                        .unwrap_or("CLI intent failed");
                    eprintln!("OpenLess: {error}");
                    failed.store(true, std::sync::atomic::Ordering::Release);
                    host_for_intent.shutdown.request();
                    return;
                }
                if matches!(
                    reply["outcome"]["type"].as_str(),
                    Some("noop" | "dictation_cancelled")
                ) {
                    host_for_intent.shutdown.request();
                }
            })
        {
            eprintln!("OpenLess: failed to start CLI intent worker: {error}");
            startup_failed.store(true, std::sync::atomic::Ordering::Release);
            host.shutdown.request();
        }
    }
    let clean = if let Some(render) = renderer.filter(|_| !cli_headless) {
        // Run UI delivery independently so a full queue cannot stall backend cleanup.
        let shutdown = host.shutdown.clone();
        let events = host.host_events.clone();
        lifecycle_runtime.spawn(async move { shutdown.notify_desktop(events).await });
        desktop::run(host.clone(), &lifecycle_runtime, signals, requested_intent, render, inbox)
    } else {
        lifecycle_runtime.block_on(lifecycle::wait_and_shutdown(host.clone(), signals))
    };
    if let Some(worker) = hotkey_worker.take() {
        worker.stop();
    }
    if let Some(lease) = control_lease {
        lease.cleanup();
    }
    drop(_instance_guard);
    if !clean || startup_failed.load(std::sync::atomic::Ordering::Acquire) {
        std::process::exit(1);
    }
}

/// Builds the in-app "new version available" notification for a Linux update
/// manifest. Never downloads or installs anything: `action_url` only points at
/// the release page, which the notification center opens via `OpenExternalUrl`
/// after the host validates it.
fn update_notification_payload(
    update: &Value,
) -> Option<openless_core::types::NotificationPayload> {
    if update["newer"] != true {
        return None;
    }
    let version = update["version"].as_str().filter(|v| !v.trim().is_empty())?;
    let url = update["url"]
        .as_str()
        .filter(|url| !url.is_empty() && openless_core::validate_external_url(url).is_ok())
        .unwrap_or("https://github.com/Open-Less/openless/releases");
    Some(openless_core::types::NotificationPayload {
        level: openless_core::types::NotificationLevel::Info,
        message: version.to_owned(),
        action_url: Some(url.to_owned()),
    })
}

fn should_notify_version(last: &mut Option<String>, version: &str) -> bool {
    if last.as_deref() == Some(version) {
        return false;
    }
    *last = Some(version.to_owned());
    true
}

#[cfg(test)]
mod update_notification_tests {
    use super::*;

    #[test]
    fn update_notifications_are_deduplicated_and_fall_back_to_official_releases() {
        let payload = update_notification_payload(&json!({
            "newer": true,
            "version": "9.9.9",
            "url": "https://github.com/Open-Less/openless/releases/tag/v9.9.9",
        }))
        .expect("a newer version must notify");
        assert_eq!(payload.message, "9.9.9");
        assert_eq!(payload.level, openless_core::types::NotificationLevel::Info);
        assert_eq!(
            payload.action_url.as_deref(),
            Some("https://github.com/Open-Less/openless/releases/tag/v9.9.9")
        );
        assert!(update_notification_payload(&json!({
            "newer": false,
            "version": "9.9.9",
            "url": "https://github.com/Open-Less/openless/releases/tag/v9.9.9",
        }))
        .is_none());
        assert!(update_notification_payload(&json!({
            "newer": true,
            "version": "  ",
            "url": "",
        }))
        .is_none());
        assert!(update_notification_payload(&json!({
            "newer": true,
            "version": "1.2.3",
            "url": "file:///etc/passwd",
        }))
        .expect("an unsafe url falls back, it never fails the notification")
        .action_url
        .as_deref()
            == Some("https://github.com/Open-Less/openless/releases"));
        assert!(update_notification_payload(&json!({"newer": true, "version": "1.2.3"}))
            .expect("a missing url falls back to the official releases page")
            .action_url
            .as_deref()
            == Some("https://github.com/Open-Less/openless/releases"));
        let mut last = None;
        assert!(should_notify_version(&mut last, "1.2.3"));
        assert!(!should_notify_version(&mut last, "1.2.3"));
        assert!(should_notify_version(&mut last, "2.0.0"));
    }
}

fn initialize_logging(lpaths: &paths::LinuxPaths) {
    // Logs moved from `<data_dir>/logs` to `<state_dir>/logs`; carry the old
    // files over before the file logger opens its destination.
    if let Err(error) =
        paths::migrate_legacy_logs(&lpaths.data_dir.join("logs"), &lpaths.logs_dir)
    {
        eprintln!("[linux] legacy log migration skipped: {error}");
    }
    if let Err(error) = openless_linux_host::init_file_logger(&lpaths.state_dir) {
        eprintln!("[linux] file logger unavailable: {error}");
        static LOGGER: StderrLogger = StderrLogger;
        if log::set_logger(&LOGGER).is_ok() {
            log::set_max_level(log::LevelFilter::Info);
        }
    }
}

fn cleanup_legacy_reference_roots(lpaths: &paths::LinuxPaths) {
    for root in paths::legacy_reference_copy_roots(&lpaths.home_dir, &lpaths.data_dir) {
        match openless_core::dictation_references::cleanup_legacy_copy_root(&root) {
            Ok(Some(reason)) => log::info!("[references] legacy copy {root:?} skipped: {reason}"),
            Ok(None) => {}
            Err(error) => log::warn!("[references] legacy copy cleanup {root:?}: {error}"),
        }
    }
}

// The tray has its own thread. Wait there for capacity so GPUI can
// confirm unsaved changes before DesktopSession::quit requests shutdown.
fn send_tray_event(events: &mpsc::Sender<DesktopEvent>, event: DesktopEvent) {
    if events.blocking_send(event).is_err() {
        log::debug!("Desktop closed before tray action was delivered");
    }
}

fn spawn_tray(host: std::sync::Arc<Host>) {
    std::thread::Builder::new()
        .name("openless-tray".into())
        .spawn(move || {
            let tray = match openless_linux_host::LinuxTray::start(host.tray_active.clone()) {
                Ok(tray) => tray,
                Err(error) => {
                    host.tray_active
                        .store(false, std::sync::atomic::Ordering::Release);
                    eprintln!("[linux] 托盘注册失败：{error}");
                    return;
                }
            };
            let lang = openless_linux_host::LocalePref::from_tag("system").resolve();
            let _ = tray.set_lang(lang);
            let Some(backend) = host.backend.clone() else {
                return;
            };
            let mut updates = backend.subscribe();
            let mut styles_dirty = true;
            let mut devices_dirty = true;
            while !host.shutdown.is_requested() {
                use openless_core::{BackendEventKind as Event, EventRecvError};
                loop {
                    match updates.try_recv() {
                        Ok(event) => match event.kind {
                            Event::MicrophoneDevicesChanged => devices_dirty = true,
                            Event::StylePacksChanged(_) => styles_dirty = true,
                            Event::PreferencesChanged(_)
                            | Event::SyncStateChanged(_)
                            | Event::SyncConflictsChanged(_) => {
                                devices_dirty = true;
                                styles_dirty = true;
                            }
                            Event::BackendStopping => return,
                            _ => {}
                        },
                        Err(EventRecvError::Lagged(_)) => {
                            devices_dirty = true;
                            styles_dirty = true;
                        }
                        Err(EventRecvError::Empty) => break,
                        Err(EventRecvError::Closed) => return,
                    }
                }
                if devices_dirty {
                    if let Some(runtime) = host.runtime.clone() {
                        if let Ok(devices) =
                            runtime.block_on(backend.services().platform.microphone_devices())
                        {
                            let selected = backend.get_preferences().microphone_device_name;
                            let mics = devices
                                .into_iter()
                                .map(|device| openless_linux_host::TrayMicrophone {
                                    is_default: device.is_default,
                                    name: device.name.clone(),
                                    selected: selected == device.name,
                                })
                                .collect::<Vec<_>>();
                            let _ = tray.set_microphones(mics);
                        }
                        devices_dirty = false;
                    }
                }
                if styles_dirty {
                    let active = backend.get_preferences().active_style_pack_id;
                    if let Ok(packs) = backend.list_style_packs(&active) {
                        let styles = packs
                            .into_iter()
                            .map(|pack| openless_linux_host::TrayStyle {
                                active: pack.id == active,
                                id: pack.id.clone(),
                                name: pack.name.clone(),
                            })
                            .collect::<Vec<_>>();
                        let _ = tray.set_styles(styles);
                    }
                    styles_dirty = false;
                }
                tray.drain(|command| match command {
                    openless_linux_host::TrayCommand::ShowMain => {
                        send_tray_event(&host.host_events, DesktopEvent::Action(HostAction::ShowMain));
                    }
                    openless_linux_host::TrayCommand::Quit => {
                        send_tray_event(&host.host_events, DesktopEvent::Quit);
                    }
                    openless_linux_host::TrayCommand::ActivatePreviousStyle => {
                        let _ = backend.activate_previous_style_pack();
                    }
                    openless_linux_host::TrayCommand::SelectStyle(id) => {
                        if let Err(error) = backend.activate_style_pack(&id) {
                            eprintln!("[linux] 托盘切换风格失败：{error}");
                        }
                    }
                    openless_linux_host::TrayCommand::SelectMicrophone(device) => {
                        if let Err(error) = backend.select_microphone_device(device) {
                            eprintln!("[linux] 托盘切换麦克风失败：{error}");
                        }
                    }
                });
                if let Some(error) = tray.take_error() {
                    eprintln!("[linux] 托盘出错：{error}");
                    break;
                }
                std::thread::park_timeout(std::time::Duration::from_millis(150));
            }
        })
        .ok();
}

fn input_adapter_marker(backend: &openless_core::OpenLessBackend, adapter: &str) -> PathBuf {
    backend.data_dir().join(format!("linux-{adapter}-enabled"))
}

fn remember_input_adapter(
    backend: &openless_core::OpenLessBackend,
    adapter: &str,
    enabled: bool,
) -> Result<(), String> {
    let path = input_adapter_marker(backend, adapter);
    if enabled {
        std::fs::write(path, b"").map_err(|error| error.to_string())
    } else {
        match std::fs::remove_file(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.to_string()),
            _ => Ok(()),
        }
    }
}

fn spawn_platform_watchers(host: &std::sync::Arc<Host>) {
    let (Some(backend), Some(runtime)) = (host.backend.clone(), host.runtime.as_ref()) else {
        return;
    };
    let state = host.platform_state();
    let shutdown = host.shutdown.clone();
    let events = backend.event_publisher();
    let desktop = state.clone();
    let desktop_events = events.clone();
    let desktop_shutdown = shutdown.clone();
    runtime.spawn(async move {
        let mut permissions = desktop.permissions();
        let mut refresh = tokio::time::interval(std::time::Duration::from_secs(2));
        while !desktop_shutdown.is_requested() {
            refresh.tick().await;
            desktop.refresh_desktop().await;
            let next_permissions = desktop.permissions();
            if next_permissions != permissions {
                permissions = next_permissions;
                desktop_events.publish(
                    None,
                    openless_core::BackendEventKind::PermissionChanged(permissions.clone()),
                );
            }

        }
    });
    let _ = std::thread::Builder::new()
        .name("openless-devices".into())
        .spawn(move || {
            let mut ticks = 0_u8;
            while !shutdown.is_requested() {
                if ticks.is_multiple_of(4)
                    && state.session() != openless_linux_host::LinuxDesktopSession::Headless
                {
                    openless_linux_host::ibus::refresh_status();
                }
                if ticks == 0 && state.refresh_microphones() {
                    events.publish(None, openless_core::BackendEventKind::MicrophoneDevicesChanged);
                }
                ticks = (ticks + 1) % 12;
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
        });
}

fn data_dir() -> PathBuf {
    // Pure environment resolution (XDG + `OPENLESS_DATA_DIR` override); no
    // filesystem access, and an untrustworthy HOME degrades to an empty path.
    paths::data_dir_from_env()
}

/// The resolved log/state directory, for callers outside this crate (e.g. the
/// desktop shell exporting error logs). `None` when HOME/XDG are unusable.
pub fn state_dir() -> Option<PathBuf> {
    paths::LinuxPaths::current().ok().map(|paths| paths.state_dir)
}

fn read_json(path: &Path) -> Option<Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
}

fn init_host(
    headless: bool,
    lpaths: &paths::LinuxPaths,
    host_events: mpsc::Sender<DesktopEvent>,
) -> Host {
    let text_access = std::sync::Arc::new(openless_linux_host::TextAccess::default());
    let mut host = Host {
        headless,
        shutdown: Default::default(),
        backend: None,
        ask: None,
        runtime: None,
        settings_runtime: None,
        shortcut_recording_active: Default::default(),
        host_events,
        selection_preview_pending: Default::default(),
        voice_edit: std::sync::Arc::new(voice_edit::VoiceEdit::with_text_access(
            std::sync::Arc::clone(&text_access),
        )),
        text_access,
        global_shortcuts: Default::default(),
        tray_active: Default::default(),
        discovery: Default::default(),
        mic_monitor: Default::default(),
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => std::sync::Arc::new(runtime),
        Err(error) => {
            eprintln!("[linux] tokio 运行时创建失败：{error}");
            return host;
        }
    };
    // `lpaths` already validated HOME as a non-empty absolute path.
    let home_dir = Some(lpaths.home_dir.clone());
    let profile = if headless {
        openless_linux_host::default_linux_platform_profile()
    } else {
        openless_linux_host::linux_platform_profile(
            openless_linux_host::LinuxCapabilitySnapshot::baseline(
                openless_linux_host::LinuxDesktopSession::detect(), false, false,
            ).capabilities,
        )
    };
    let config = openless_core::BackendConfig {
        data_dir: lpaths.data_dir.clone(),
        cache_dir: lpaths.cache_dir.clone(),
        home_dir,
        ..openless_core::BackendConfig::for_profile(profile)
    };
    let host_actions = std::sync::Arc::new(if headless {
        openless_linux_host::LinuxHostActions::headless()
    } else {
        let desktop = host.host_events.clone();
        let (events, mut commands) = mpsc::unbounded_channel();
        runtime.spawn(async move {
            loop {
                tokio::select! {
                    _ = desktop.closed() => break,
                    next = commands.recv() => {
                        let Some(next) = next else { break };
                        if desktop.send(next).await.is_err() {
                            break;
                        }
                    }
                }
            }
        });
        let preview = host.selection_preview_pending.clone();
        openless_linux_host::LinuxHostActions::direct(move |action| {
            use std::sync::atomic::Ordering;
            match &action {
                HostAction::ShowSelectionPreview => preview.store(true, Ordering::Release),
                HostAction::HideSelectionPreview => preview.store(false, Ordering::Release),
                _ => {}
            }
            events.send(DesktopEvent::Action(action)).map_err(|_| {
                openless_core::BackendError::new(
                    openless_core::BackendErrorCode::Platform,
                    "Desktop window queue is unavailable",
                )
            })
        })
    });
    let _guard = runtime.enter();
    let usage_events = host.host_events.clone();
    match openless_linux_host::LinuxBackendBuilder::from_shared_providers_with_usage_listener(
        config,
        openless_desktop_host::usage::listener(move || {
            let events = usage_events.clone();
            async move { events.send(DesktopEvent::UsageChanged).await.is_ok() }
        }),
    )
    .and_then(|builder| {
        builder
            .with_host_actions(host_actions)
            .with_text_access(host.text_access.clone())
            .with_platform_state(host.platform_state())
            .with_text_inserter(std::sync::Arc::new(
                openless_linux_host::LinuxTextInserter::new(host.text_access.clone()),
            ))
            .build()
    }) {
        Ok(runtime_parts) => {
            println!("[linux] 后端就绪（openless-core 已装配）");

            match runtime.block_on(runtime_parts.backend.start()) {
                Ok(_) => println!("[linux] 后端已启动"),
                Err(error) => log::error!("{}", startup_failure_log(&error)),
            }

            match runtime_parts.backend.ensure_runtime_ready() {
                Ok(()) => {}
                Err(error) => eprintln!("[linux] 运行时就绪检查未通过：{error}"),
            }
            {
                let backend = runtime_parts.backend.clone();
                let mut events = backend.subscribe();
                runtime.spawn(async move {
                    let mut last = None;
                    let mut current = openless_desktop_host::live_settings::LiveSettings::default();
                    loop {
                        let prefs = backend.get_preferences();
                        let ready = backend.ensure_runtime_ready().is_ok();
                        if ready {
                            current.apply(&backend, &prefs).await;
                        }
                        let config = openless_core::RemoteInputConfig {
                            enabled: prefs.remote_input_enabled,
                            port: prefs.remote_input_port,
                        };
                        if ready && last.as_ref() != Some(&config) {
                            last = Some(config.clone());
                            if let Err(error) =
                                backend.services().remote_input.configure(config).await
                            {
                                log::warn!("[linux] remote input configuration failed: {error}");
                            }
                        }
                        loop {
                            match events.recv().await {
                                Ok(event)
                                    if matches!(
                                        event.kind,
                                        openless_core::BackendEventKind::PreferencesChanged(_)
                                            | openless_core::BackendEventKind::SyncStateChanged(_)
                                    ) =>
                                {
                                    break
                                }
                                Err(openless_core::EventRecvError::Closed) => return,
                                Err(openless_core::EventRecvError::Lagged(_)) => break,
                                _ => {}
                            }
                        }
                    }
                });
            }
            if !headless {
                let mut notification_events = runtime_parts.backend.subscribe();
                runtime.spawn(async move {
                    loop {
                        match notification_events.recv().await {
                            Ok(event) => {
                                if let Some(notice) =
                                    openless_linux_host::notifications::from_backend_event(&event)
                                {
                                    openless_linux_host::notifications::publish(notice);
                                }
                            }
                            Err(
                                openless_core::EventRecvError::Lagged(_)
                                | openless_core::EventRecvError::Empty,
                            ) => continue,
                            Err(openless_core::EventRecvError::Closed) => break,
                        }
                    }
                });
            }
            let ask =
                std::sync::Arc::new(ask::AskHost::new(runtime_parts.backend.clone()));
            let ask_policy = ask.clone();
            let backend_policy = runtime_parts.backend.clone();
            let mut policy_events = backend_policy.subscribe();
            runtime.spawn(async move {
                let mut keep = backend_policy.get_preferences().qa_save_history;
                loop {
                    match policy_events.recv().await {
                        Ok(event)
                            if matches!(
                                event.kind,
                                openless_core::BackendEventKind::PreferencesChanged(_)
                            ) => {}
                        Err(openless_core::EventRecvError::Lagged(_)) => {}
                        Err(openless_core::EventRecvError::Closed) => break,
                        _ => continue,
                    }
                    let next = backend_policy.get_preferences().qa_save_history;
                    if keep && !next {
                        ask_policy.revoke();
                    }
                    keep = next;
                }
            });
            host.ask = Some(ask);
            host.backend = Some(runtime_parts.backend);
            host.settings_runtime = Some(runtime_parts.settings_runtime);
        }
        Err(error) => eprintln!("[linux] 后端装配失败：{error}"),
    }
    host.runtime = Some(runtime);
    host
}

fn persist_preferences(
    host: &Host,
    backend: &openless_core::OpenLessBackend,
    mutate: impl FnOnce(&mut openless_core::UserPreferences),
) -> Result<(), String> {
    let runtime_settings = host
        .settings_runtime
        .as_deref()
        .ok_or_else(|| "设置运行时未就绪".to_string())?;
    let (mut draft, revision) = backend.settings_snapshot();
    mutate(&mut draft);
    backend
        .update_settings(
            draft,
            openless_core::SettingsUpdateOptions {
                expected_preferences_revision: Some(revision),
                ..openless_core::SettingsUpdateOptions::STRICT
            },
            runtime_settings,
        )
        .map_err(|error| error.to_string())?;
    Ok(())
}

fn permission_status(state: openless_core::PermissionState) -> &'static str {
    match state {
        openless_core::PermissionState::Granted => "granted",
        openless_core::PermissionState::Denied => "denied",
        openless_core::PermissionState::Restricted => "restricted",
        openless_core::PermissionState::NoDevice => "noDevice",
        openless_core::PermissionState::Unsupported => "notApplicable",
        openless_core::PermissionState::Unknown => "notDetermined",
    }
}

fn parse_session_arg(args: &Value, key: &str) -> Result<openless_core::SessionId, String> {
    let raw = required_str(args, key)?;
    let uuid = uuid::Uuid::parse_str(raw).map_err(|error| error.to_string())?;
    Ok(openless_core::SessionId::from_uuid(uuid))
}

fn shortcut_arg(
    args: &Value,
    optional: bool,
) -> Result<Option<openless_core::shared_types::ShortcutBinding>, String> {
    let raw = args.get("binding").cloned().unwrap_or(Value::Null);
    if raw.is_null() {
        return if optional {
            Ok(None)
        } else {
            Err("缺少参数 binding".to_string())
        };
    }
    let binding: openless_core::shared_types::ShortcutBinding =
        serde_json::from_value(raw).map_err(|error| error.to_string())?;
    openless_core::validate_shortcut_binding(
        &binding,
        &openless_linux_host::default_linux_platform_profile(),
    )
    .map_err(|error| format!("{error:?}"))?;
    Ok(Some(binding))
}

fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

fn combo_binding(args: &Value) -> Result<openless_core::shared_types::ComboBinding, String> {
    serde_json::from_value(args.get("binding").cloned().unwrap_or(Value::Null))
        .map_err(|error| error.to_string())
}

fn validate_combo(binding: &openless_core::shared_types::ComboBinding) -> Result<(), String> {
    const MODIFIERS: [&str; 8] = [
        "shift", "ctrl", "control", "alt", "option", "super", "meta", "win",
    ];
    let primary = binding.primary.trim();
    if primary.is_empty() {
        return Err("组合键缺少主键".to_string());
    }
    if MODIFIERS
        .iter()
        .any(|name| primary.eq_ignore_ascii_case(name))
    {
        return Err(format!("「{primary}」是修饰键，需要再配一个主键"));
    }
    let shortcut = openless_core::shared_types::ShortcutBinding {
        primary: binding.primary.clone(),
        modifiers: binding.modifiers.clone(),
    };

    openless_core::reject_bare_shift_dictation_shortcut(&shortcut)
        .map_err(|error| error.to_string())?;
    openless_core::validate_shortcut_binding(
        &shortcut,
        &openless_linux_host::default_linux_platform_profile(),
    )
    .map_err(|error| error.to_string())
}

fn arg_bool(args: &Value, key: &str) -> Result<bool, String> {
    args.get(key)
        .and_then(|value| value.as_bool())
        .ok_or_else(|| format!("缺少参数 {key}"))
}

fn polish_mode(args: &Value) -> Result<openless_core::PolishMode, String> {
    let raw = args
        .get("mode")
        .cloned()
        .ok_or_else(|| "缺少参数 mode".to_string())?;
    serde_json::from_value(raw).map_err(|error| format!("未知的润色模式：{error}"))
}

async fn fetch_update_manifest(
    channel: openless_linux_host::update_check::UpdateChannel,
) -> Result<Option<Value>, String> {
    // The published binary manifest currently covers x86_64 only. An ARM
    // installation must never be offered an incompatible update.
    if !cfg!(target_arch = "x86_64") {
        return Ok(None);
    }
    let (path, suffix) = match channel {
        openless_linux_host::update_check::UpdateChannel::Stable => ("stable", ""),
        openless_linux_host::update_check::UpdateChannel::Beta => ("beta", "-beta"),
    };
    let url = format!("https://dl.aeoform.com/updates/{path}/latest-linux-x86_64{suffix}.json");
    let response = openless_core::net::send_with_retry(|| {
        openless_core::net::http()
            .get(&url)
            .timeout(std::time::Duration::from_secs(15))
    })
    .await
    .map_err(|error| error.to_string())?;
    if response.status().as_u16() == 404 {
        return openless_linux_host::update_check::check(channel)
            .await
            .map(|result| {
                result.map(|release| {
                    json!({
                        "version": release.latest.version,
                        "url": release.latest.url,
                        "currentVersion": release.current,
                        "newer": release.newer,
                    })
                })
            });
    }
    if !response.status().is_success() {
        return Err(format!("更新清单: HTTP {}", response.status()));
    }
    let body: Value = response.json().await.map_err(|error| error.to_string())?;
    let Some(version) = body.get("version").and_then(|value| value.as_str()) else {
        return Ok(None);
    };
    let current = openless_linux_host::update_check::app_version();
    Ok(Some(json!({
        "version": version,
        "notes": body.get("notes").cloned().unwrap_or(Value::Null),
        "pubDate": body.get("pub_date").cloned().unwrap_or(Value::Null),
        "url": format!("https://github.com/Open-Less/openless/releases/tag/v{version}"),
        "currentVersion": current,
        "newer": openless_linux_host::update_check::is_newer(current, version),
    })))
}

impl Host {
    fn platform_state(&self) -> openless_linux_host::LinuxPlatformState {
        openless_linux_host::LinuxPlatformState {
            headless: self.headless,
            #[cfg(target_os = "linux")]
            text_access: Some(self.text_access.clone()),
            #[cfg(target_os = "linux")]
            global_shortcuts: Some(self.global_shortcuts.clone()),
            tray_active: Some(self.tray_active.clone()),
            discovery: self.discovery.clone(),
        }
    }
}

fn json_value<T: serde::Serialize>(value: T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

fn required_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(|value| value.as_str())
        .ok_or_else(|| format!("缺少参数 {key}"))
}

fn channel_kind(kind: Option<&str>) -> Option<openless_core::ChannelKind> {
    match kind {
        Some("asr") => Some(openless_core::ChannelKind::Asr),
        Some("llm") => Some(openless_core::ChannelKind::Llm),
        _ => None,
    }
}

fn startup_failure_log(error: &openless_core::BackendError) -> String {
    format!(
        "[linux] backend startup failed: stage=backend.start code={:?}",
        error.code
    )
}

#[cfg(test)]
mod runtime_tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn tray_quit_waits_for_the_ui_with_a_full_queue() {
        let (send, mut receive) = mpsc::channel(1);
        send.try_send(DesktopEvent::UsageChanged).unwrap();
        let tray = std::thread::spawn(move || send_tray_event(&send, DesktopEvent::Quit));
        assert!(matches!(receive.blocking_recv(), Some(DesktopEvent::UsageChanged)));
        tray.join().unwrap();
        assert!(matches!(receive.try_recv(), Ok(DesktopEvent::Quit)));
    }

    fn test_host(dir: &Path) -> Host {
        openless_linux_host::install_host_ports().unwrap();
        let backend = openless_core::OpenLessBackend::new(
            openless_core::BackendConfig {
                data_dir: dir.to_owned(),
                ..openless_core::BackendConfig::for_profile(
                    openless_linux_host::default_linux_platform_profile(),
                )
            },
            openless_core::BackendDependencies::unsupported(),
        )
        .unwrap();
        let (host_events, _) = mpsc::channel(16);
        Host {
            headless: true,
            shutdown: Default::default(),
            backend: Some(Arc::new(backend)),
            runtime: None,
            settings_runtime: None,
            shortcut_recording_active: Default::default(),
            host_events,
            selection_preview_pending: Default::default(),
            ask: None,
            voice_edit: Default::default(),
            text_access: Default::default(),
            global_shortcuts: Default::default(),
            tray_active: Default::default(),
            discovery: Default::default(),
            mic_monitor: Default::default(),
        }
    }

    #[test]
    fn cli_and_gui_share_local_preferences_without_cloud_or_wallet() {
        let dir =
            std::env::temp_dir().join(format!("openless-local-config-{}", uuid::Uuid::new_v4()));
        let mut host = test_host(&dir);
        host.runtime = Some(Arc::new(tokio::runtime::Runtime::new().unwrap()));
        host.settings_runtime = Some(Arc::new(openless_core::NoopSettingsRuntime));
        let before = ctl::handle_request(&host, &json!({"cmd":"config_get"}));
        assert_eq!(before["ok"], true);
        assert_eq!(
            before["result"],
            dispatch(&host, "get_settings_snapshot", &json!({})).unwrap()
        );
        let enabled = !before["result"]["preferences"]["autoUpdateCheck"]
            .as_bool()
            .unwrap();
        let written = ctl::handle_request(
            &host,
            &json!({"cmd":"config_set", "edits":{"/autoUpdateCheck":enabled}}),
        );
        assert_eq!(written["ok"], true, "{written}");
        let after = dispatch(&host, "get_settings_snapshot", &json!({})).unwrap();
        assert_eq!(after["preferences"]["autoUpdateCheck"], enabled);
        assert_ne!(after["revision"], before["result"]["revision"]);
        assert_eq!(
            dispatch(&host, "desktop_ready", &json!({})).unwrap(),
            json!({"requested":false}),
            "headless/CLI requests cannot trigger a desktop unlock"
        );
        drop(host);
        let reopened = test_host(&dir);
        assert_eq!(dispatch(&reopened, "get_settings_snapshot", &json!({})).unwrap()["preferences"], after["preferences"],
            "CLI edits must persist in the same standard local preferences GUI reads (revisions are process-local)");
        drop(reopened);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn channel_creation_preserves_provider_and_name_at_dispatch() {
        let dir = std::env::temp_dir().join(format!("openless-channel-{}", uuid::Uuid::new_v4()));
        let mut host = test_host(&dir);
        let deps = openless_core::BackendDependencies {
            credential_store: Arc::new(openless_core::InMemoryCredentialStore::default()),
            ..openless_core::BackendDependencies::unsupported()
        };
        host.backend = Some(Arc::new(
            openless_core::OpenLessBackend::new(
                openless_core::BackendConfig {
                    data_dir: dir.clone(),
                    ..openless_core::BackendConfig::for_profile(
                        openless_linux_host::default_linux_platform_profile(),
                    )
                },
                deps,
            )
            .unwrap(),
        ));
        host.runtime = Some(Arc::new(tokio::runtime::Runtime::new().unwrap()));
        for kind in ["asr", "llm"] {
            for name in ["", "My provider"] {
                let id = dispatch(
                    &host,
                    "create_channel",
                    &json!({"kind":kind,"name":name,"providerType":"custom"}),
                )
                .unwrap();
                let channels = dispatch(&host, "list_channels", &json!({"kind":kind})).unwrap();
                let item = channels
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|c| c["id"] == id)
                    .unwrap();
                assert_eq!(item["providerType"], "custom");
                assert_eq!(item["name"], name);
                assert_eq!(
                    dispatch(
                        &host,
                        "delete_channel_if_blank",
                        &json!({"kind":kind,"id":id})
                    )
                    .unwrap(),
                    json!(name.is_empty())
                );
            }
        }
        drop(host);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn history_commands_preserve_quick_note_audio_and_delete_matching_recordings() {
        fn recording_files(dir: &Path, id: &str) -> [PathBuf; 2] {
            ["recordings", "quick-notes/recordings"].map(|folder| dir.join(folder).join(format!("{id}.wav")))
        }
        let dir = std::env::temp_dir().join(format!("openless-history-{}", uuid::Uuid::new_v4()));
        let host = test_host(&dir);
        let backend = host.backend.as_ref().unwrap();
        let mut ids = Vec::new();
        for (source, error) in [
            ("voice", Some("transcribeFailed")),
            ("voice", None),
            ("quick_note", None),
        ] {
            let id = uuid::Uuid::new_v4().to_string();
            let entry: openless_core::DictationSession = serde_json::from_value(json!({"id":id,"source":source,
                "createdAt":"2026-01-01T00:00:00Z","rawTranscript":"before","finalText":"before","mode":"raw",
                "insertStatus":"notRequested","errorCode":error,"hasAudioRecording":true})).unwrap();
            backend.append_history(entry.clone(), 0, None).unwrap();
            for wav in recording_files(&dir, &id) {
                std::fs::create_dir_all(wav.parent().unwrap()).unwrap();
                std::fs::write(wav.with_extension("raw.wav"), b"raw").unwrap();
                std::fs::write(
                    wav,
                    openless_core::audio::encode_dictation_wav(&[0, 0]).unwrap(),
                )
                .unwrap();
            }
            ids.push(id);
        }
        dispatch(&host, "clear_history", &json!({})).unwrap();
        assert_eq!(backend.list_history().unwrap()[0].id, ids[2]);
        for (idx, id) in ids.iter().enumerate() {
            for wav in recording_files(&dir, id) {
                assert_eq!(wav.exists(), idx == 2);
                assert_eq!(wav.with_extension("raw.wav").exists(), idx == 2);
            }
        }
        let play = dispatch(&host, "read_audio_recording", &json!({"sessionId":ids[2]})).unwrap();
        assert!(play
            .as_str()
            .unwrap()
            .starts_with("data:audio/wav;base64,UklGR"));
        dispatch(&host, "delete_history_entry", &json!({"id":ids[2]})).unwrap();
        for wav in recording_files(&dir, &ids[2]) {
            assert!(!wav.exists() && !wav.with_extension("raw.wav").exists());
        }
        drop(host);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn typography_is_local_and_an_invalid_write_cannot_replace_a_saved_choice() {
        let dir = std::env::temp_dir().join(format!("openless-type-{}", uuid::Uuid::new_v4()));
        let mut host = test_host(&dir);
        let (tx, mut events) = mpsc::channel(2);
        host.host_events = tx;
        std::fs::create_dir_all(&dir).unwrap();
        let legacy = json!({"version":1,"width":"wide","fonts":{"ui":"cjk","body":"serif","title":"song","code":"menlo","numbers":"mono"}});
        assert_eq!(
            dispatch(&host, "get_linux_typography", &Value::Null).unwrap(),
            Value::Null
        );
        let mut defaults = legacy.clone();
        defaults["scrollbar_visibility"] = json!("system");
        defaults["sidebar_groups"] = json!([false, false]);
        let mut custom = defaults.clone();
        custom["scrollbar_visibility"] = json!("when_scrolling");
        custom["sidebar_groups"] = json!([true, false]);
        for (input, expected) in [(&legacy, &defaults), (&custom, &custom)] {
            let result =
                dispatch(&host, "set_linux_typography", &json!({"typography":input})).unwrap();
            assert_eq!(&result, expected);
            let DesktopEvent::TypographyChanged(saved) = events.try_recv().unwrap() else {
                panic!("expected committed typography");
            };
            assert_eq!(&json!(saved), expected);
            assert_eq!(
                &dispatch(&host, "get_linux_typography", &Value::Null).unwrap(),
                expected
            );
        }
        let mut bad = custom.clone();
        bad["fonts"]["body"] = json!("unknown");
        assert!(dispatch(&host, "set_linux_typography", &json!({"typography":bad})).is_err());
        assert!(events.try_recv().is_err());
        drop(host);
        assert_eq!(
            dispatch(&test_host(&dir), "get_linux_typography", &Value::Null).unwrap(),
            custom
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn vocabulary_group_commands_preserve_revisions() {
        let dir =
            std::env::temp_dir().join(format!("openless-vocab-http-{}", uuid::Uuid::new_v4()));
        let host = test_host(&dir);
        let call = |command: &str, args: Value| dispatch(&host, command, &args).unwrap();
        assert_eq!(call("list_vocab_groups", json!({})), json!([null, []]));
        let id = "user-0123456789abcdef0123456789abcdef";
        let draft = json!({"id":id, "name":"Work", "phrases":["OpenLess"]});
        let saved = call("write_vocab_group", json!({"expected":null,"draft":draft}));
        assert_eq!(saved, draft);
        assert_eq!(
            call("set_active_vocab_group", json!({"id":id})),
            Value::Null
        );
        assert_eq!(call("list_vocab_groups", json!({})), json!([id, [draft]]));
        assert_eq!(
            call(
                "append_vocab_phrases",
                json!({"groupId":id,"phrases":["OpenLess","Qt"]})
            ),
            json!(1)
        );
        let mut stale_draft = draft.clone();
        stale_draft["name"] = json!("Renamed");
        assert!(dispatch(
            &host,
            "write_vocab_group",
            &json!({"expected":draft,"draft":stale_draft})
        )
        .is_err());
        let current = call("list_vocab_groups", json!({}))[1][0].clone();
        let mut renamed = current.clone();
        renamed["name"] = json!("Renamed");
        assert_eq!(
            call(
                "write_vocab_group",
                json!({"expected":current,"draft":renamed})
            ),
            renamed
        );
        assert_eq!(
            call("set_active_vocab_group", json!({"id":null})),
            Value::Null
        );
        assert_eq!(
            call(
                "append_vocab_phrases",
                json!({"groupId":null,"phrases":["Default word"]})
            ),
            json!(1)
        );
        assert_eq!(
            call("list_vocab", json!({}))[0]["phrase"],
            json!("Default word")
        );
        let mut store = call("list_vocab_presets", json!({}));
        store["custom"] = json!([]);
        call("save_vocab_presets", json!({"store":store}));
        assert_eq!(call("list_vocab_groups", json!({})), json!([null, []]));
        assert!(dispatch(
            &host,
            "append_vocab_phrases",
            &json!({"groupId":17,"phrases":[]})
        )
        .is_err());
        assert!(dispatch(&host, "write_vocab_group", &json!({})).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn sensitive_error() -> openless_core::BackendError {
        let mut error = openless_core::BackendError::new(
            openless_core::BackendErrorCode::Provider,
            "https://user:message-secret@example.com?token=message-secret",
        );
        error.details = Some(json!({"apiKey": "details-secret"}));
        error
    }

    #[test]
    fn failure_logs_omit_free_form_errors_and_request_arguments() {
        let error = sensitive_error();
        assert_eq!(
            startup_failure_log(&error),
            "[linux] backend startup failed: stage=backend.start code=Provider"
        );
    }

    #[test]
    fn fresh_logger_creates_exportable_runtime_logs() {
        const CHILD: &str = "OPENLESS_RUNTIME_LOG_TEST";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "runtime_tests::fresh_logger_creates_exportable_runtime_logs",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .env_remove("OPENLESS_LOG")
                .env_remove("RUST_LOG")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
            return;
        }
        let dir =
            std::env::temp_dir().join(format!("openless-runtime-log-{}", uuid::Uuid::new_v4()));
        let state_dir = dir.join("state");
        // Fixture keeps data_dir/state_dir explicit so the test never reads
        // the real HOME or XDG_* environment.
        let lpaths = paths::LinuxPaths::fixture(&dir);
        initialize_logging(&lpaths);
        log::info!("runtime-log-probe");
        let error = sensitive_error();
        log::error!("{}", startup_failure_log(&error));
        log::logger().flush();
        assert!(openless_linux_host::log_path(&state_dir).is_file());
        assert_eq!(
            openless_linux_host::log_path(&state_dir),
            state_dir.join("logs/openless.log"),
            "logs must live under the state directory"
        );
        let destination = dir.join("export.log");
        openless_linux_host::export_error_logs(&state_dir, &destination).unwrap();
        let exported = std::fs::read_to_string(destination).unwrap();
        assert!(exported.contains("runtime-log-probe"));
        assert!(exported.contains("backend startup failed: stage=backend.start code=Provider"));
        for secret in [
            "message-secret",
            "details-secret",
            "request-secret",
            "apiKey",
        ] {
            assert!(!exported.contains(secret), "leaked {secret}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn headless_permission_and_settings_commands_separate_query_from_guidance() {
        let dir = std::env::temp_dir().join(format!(
            "openless-linux-permissions-{}",
            uuid::Uuid::new_v4()
        ));
        let runtime = Arc::new(tokio::runtime::Runtime::new().unwrap());
        let backend_runtime = {
            let _guard = runtime.enter();
            openless_linux_host::LinuxBackendBuilder::new(
                openless_core::BackendConfig {
                    data_dir: dir.clone(),
                    ..openless_core::BackendConfig::for_profile(
                        openless_linux_host::default_linux_platform_profile(),
                    )
                },
                Arc::new(openless_core::testing::FixtureTranscriptionEngine::successful("raw", 0)),
                Arc::new(openless_core::testing::FixtureTextPolisher::successful("polished")),
            )
            .with_credential_store(Arc::new(openless_core::InMemoryCredentialStore::default()))
            .with_platform_state(openless_linux_host::LinuxPlatformState {
                headless: true,
                ..Default::default()
            })
            .build()
            .unwrap()
        };
        let (host_events, _) = mpsc::channel(16);
        let host = Host {
            headless: true,
            shutdown: Default::default(),
            backend: Some(backend_runtime.backend),
            runtime: Some(runtime),
            settings_runtime: Some(backend_runtime.settings_runtime),
            shortcut_recording_active: Default::default(),
            host_events,
            selection_preview_pending: Default::default(),
            ask: None,
            voice_edit: Default::default(),
            text_access: Default::default(),
            global_shortcuts: Default::default(),
            tray_active: Default::default(),
            discovery: Default::default(),
            mic_monitor: Default::default(),
        };

        assert_eq!(
            dispatch(&host, "check_accessibility_permission", &json!({})).unwrap(),
            json!("notApplicable")
        );
        let mic_query = dispatch(&host, "check_microphone_permission", &json!({})).unwrap();
        assert!(mic_query.as_str().is_some());

        let open_err = dispatch(&host, "open_system_settings", &json!({"pane": "microphone"}))
            .expect_err("headless settings open must return actionable failure, never fake opened");
        assert!(open_err.contains("wpctl status") || open_err.contains("headless"));

        let bad_pane = dispatch(
            &host,
            "open_system_settings",
            &json!({"pane": "file:///etc/passwd"}),
        )
        .expect_err("invalid settings pane must be rejected");
        assert!(bad_pane.contains("Unsupported Linux settings pane"));

        let access_req = dispatch(&host, "request_accessibility_permission", &json!({}))
            .expect_err("headless accessibility guidance must not fabricate granted");
        assert!(access_req.contains("headless"));

        let ping = ctl::handle_request(&host, &json!({"cmd": "ping"}));
        assert_eq!(ping["ok"], true);
        assert_eq!(ping["headless"], true);

        let status = ctl::handle_request(&host, &json!({"cmd": "status"}));
        assert_eq!(status["ok"], true);
        assert_eq!(status["presentation"]["tray"], false);
        assert_eq!(status["capabilities"]["supportsTray"], false);
        assert_eq!(status["capabilities"]["supportsDesktopHotkey"], false);
        assert_eq!(status["permissions"]["accessibility"], "notApplicable");
        assert_eq!(
            status["hotkeyStatus"],
            dispatch(&host, "get_hotkey_status", &json!({})).unwrap()
        );
        assert_eq!(status["hotkeyStatus"]["adapter"], "unavailable");
        assert_eq!(status["hotkeyStatus"]["state"], "failed");
        assert_eq!(status["adapters"]["x11Hotkeys"], false);
        assert_eq!(status["adapters"]["fcitx5Hotkeys"], false);

        drop(host);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn desktop_launch_routes_headless_and_gui_intents_explicitly() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = test_host(dir.path());
        host.runtime = Some(Arc::new(tokio::runtime::Runtime::new().unwrap()));

        let show_main = ctl::handle_request(
            &host,
            &json!({"cmd": "desktop_launch", "intent": {"kind": "show_main"}}),
        );
        assert_eq!(show_main["ok"], false, "{show_main}");
        assert!(
            show_main["error"]
                .as_str()
                .is_some_and(|message| message.contains("headless")),
            "{show_main}"
        );

        let cancel = ctl::handle_request(
            &host,
            &json!({"cmd": "desktop_launch", "intent": {"kind": "cli", "intent": "cancel_dictation"}}),
        );
        assert_eq!(cancel, json!({"ok": true, "outcome": {"type": "noop"}}));

        for intent in ["toggle_dictation", "toggle_qa"] {
            let reply = ctl::handle_request(
                &host,
                &json!({"cmd": "desktop_launch", "intent": {"kind": "cli", "intent": intent}}),
            );
            assert_eq!(reply["ok"], false, "{intent}: {reply}");
            assert!(
                reply["error"]
                    .as_str()
                    .is_some_and(|message| !message.is_empty() && !message.contains("unknown control command")),
                "{intent}: {reply}"
            );
            assert!(reply.get("errorCode").is_some(), "{intent}: {reply}");
        }

        let invalid = ctl::handle_request(
            &host,
            &json!({"cmd": "desktop_launch", "intent": {"kind": "bogus"}}),
        );
        assert_eq!(invalid["ok"], false);
        assert_eq!(invalid["error"], "Invalid launcher command");

        let (tx, mut rx) = mpsc::channel(8);
        host.headless = false;
        host.host_events = tx;

        assert_eq!(
            ctl::handle_request(
                &host,
                &json!({"cmd": "desktop_launch", "intent": {"kind": "show_main"}}),
            ),
            json!({"ok": true})
        );
        assert!(matches!(
            rx.try_recv(),
            Ok(DesktopEvent::Action(HostAction::ShowMain))
        ));

        for (wire, expected) in [
            ("toggle_dictation", openless_core::CliIntent::ToggleDictation),
            ("toggle_qa", openless_core::CliIntent::ToggleQa),
            ("cancel_dictation", openless_core::CliIntent::CancelDictation),
        ] {
            let reply = ctl::handle_request(
                &host,
                &json!({"cmd": "desktop_launch", "intent": {"kind": "cli", "intent": wire}}),
            );
            assert_eq!(reply, json!({"ok": true}), "{wire}");
            assert!(
                matches!(rx.try_recv(), Ok(DesktopEvent::Command(actual)) if actual == expected),
                "{wire}"
            );
        }

        drop(rx);
        let closed = ctl::handle_request(
            &host,
            &json!({"cmd": "desktop_launch", "intent": {"kind": "show_main"}}),
        );
        assert_eq!(closed["ok"], false, "{closed}");
        assert!(
            closed["error"]
                .as_str()
                .is_some_and(|message| !message.is_empty()),
            "{closed}"
        );
    }
}
