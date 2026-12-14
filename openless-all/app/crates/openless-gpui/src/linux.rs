mod overlay;
mod shortcut;
pub(crate) use overlay::set_capsule_dark;
pub use shortcut::ShortcutCapture;

use std::{path::PathBuf, sync::Arc, thread, time::Duration};

use anyhow::{Context, Result};
use async_channel::Sender;
use openless_core::{BackendConfig, OpenLessBackend, ports::HostAction};
use openless_linux_host::{
    Fcitx5HotkeyListener, GlobalShortcuts, LinuxBackendBuilder, LinuxCapabilitySnapshot,
    LinuxHostActions, LinuxHotkeyEvent, LinuxLaunchIntent, LinuxNativeRuntime, LinuxTextInserter,
    LinuxTray, SingleInstanceBroker, SingleInstanceRole, TextAccess, TrayCommand, X11HotkeyListener,
};

use crate::Message;
use openless_core::{BackendEventKind, EventRecvError};
use openless_linux_control::native_control::{InstanceGuard, NativeControl, claim_single_instance};

pub fn data_dir() -> Result<PathBuf> {
    anyhow::ensure!(
        openless_linux_host::INSTALL_DIRECTORY == env!("OPENLESS_DATA_DIR_NAME")
            && openless_linux_host::INSTALL_ID == env!("OPENLESS_APP_ID"),
        "Linux host and GPUI build identities differ"
    );
    if let Some(dir) = std::env::var_os("OPENLESS_DATA_DIR") {
        return Ok(dir.into());
    }
    let base = match std::env::var_os("XDG_DATA_HOME") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("HOME").context("HOME")?).join(".local/share"),
    };
    Ok(base.join(env!("OPENLESS_DATA_DIR_NAME")))
}

pub struct Host {
    pub backend: Arc<OpenLessBackend>,
    runtime: LinuxNativeRuntime,
    control: NativeControl,
    _instance: InstanceGuard,
    tray: Option<LinuxTray>,
}

pub(crate) fn set_shortcut_portal(
    portal: &GlobalShortcuts,
    backend: &OpenLessBackend,
    sender: &Sender<Message>,
    enable: bool,
) -> Result<()> {
    use openless_core::DictationPhase as Phase;

    if !enable {
        portal.disable();
        return Ok(());
    }
    let idle = || {
        matches!(
            backend.snapshot().dictation.phase,
            Phase::Idle | Phase::Completed | Phase::Cancelled | Phase::Failed
        )
    };
    anyhow::ensure!(
        idle(),
        "Stop recording before authorizing desktop shortcuts"
    );
    if sender.is_closed() {
        return Ok(());
    }
    portal.enable(&backend.get_preferences())?;
    if sender.is_closed() || !idle() {
        portal.disable();
        anyhow::bail!("Desktop shortcut authorization interrupted");
    }
    portal.check_preferences(&backend.get_preferences());
    Ok(())
}

impl Host {
    pub fn tray_available(&self) -> bool {
        self.tray.is_some()
    }

    pub fn shortcut_portal(&self) -> Option<Arc<GlobalShortcuts>> {
        // This host has no silent restore API. Share its existing session and
        // event queue; only the explicit Shortcuts action may call enable().
        std::env::var_os("WAYLAND_DISPLAY").filter(|display| !display.is_empty())?;
        std::env::var_os("DBUS_SESSION_BUS_ADDRESS")?;
        Some(self.control.global_shortcuts())
    }

    pub fn open(
        dir: &std::path::Path,
        executor: &Arc<tokio::runtime::Runtime>,
    ) -> Result<Option<Self>> {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        let args: Vec<_> = std::env::args().collect();
        let intent = LinuxLaunchIntent::from_args(&args);
        let broker = match SingleInstanceBroker::acquire_or_forward(
            &dir.join("desktop.lock"),
            &dir.join("desktop.sock"),
            intent.clone(),
        )? {
            SingleInstanceRole::Primary(broker) => Arc::new(broker),
            SingleInstanceRole::Forwarded => return Ok(None),
        };
        let instance = claim_single_instance(dir)?;
        crate::profile_copy::activate(dir)?;
        let profile = openless_linux_host::linux_platform_profile(
            LinuxCapabilitySnapshot::detect(true).capabilities,
        );
        let config = BackendConfig {
            data_dir: dir.to_owned(),
            cache_dir: dir.join("cache"),
            home_dir: std::env::var_os("HOME").map(PathBuf::from),
            locale: sys_locale::get_locale().unwrap_or_else(|| "en-US".into()),
            ..BackendConfig::for_profile(profile)
        };
        let text_access = Arc::new(TextAccess::default());
        let parts = LinuxBackendBuilder::from_shared_providers(config)?
            .with_text_inserter(Arc::new(LinuxTextInserter::new(text_access.clone())))
            .with_host_actions(Arc::new(LinuxHostActions::new(None)))
            .build()?;
        parts
            .backend
            .bind_restore_runtime_effects(Arc::new(crate::RestoreEffects))?;
        let hotkeys = openless_linux_host::fcitx5_available()
            .then(Fcitx5HotkeyListener::start)
            .and_then(Result::ok);
        let settings = parts.settings_runtime.clone();
        let runtime = executor.block_on(LinuxNativeRuntime::start(parts, Some(broker), hotkeys))?;
        let control = NativeControl::attach(
            runtime.host().backend().clone(),
            executor.clone(),
            settings,
            text_access,
            dir,
        )?;
        crate::platform_voice_edit::bind_linux(control.editor());
        if let LinuxLaunchIntent::Cli(_) = &intent {
            executor.block_on(runtime.host().dispatch_launch_intent(intent))?;
        }
        let locale = crate::preferences::load(dir)
            .map(|prefs| prefs.locale)
            .unwrap_or_else(|_| "system".into());
        let tray = LinuxTray::start_with_voice_edit(
            crate::locale::Catalog::new(&locale).text("voiceEdit.title"),
            crate::platform_voice_edit::start,
        )
        .inspect_err(|error| eprintln!("OpenLess tray: {error}"))
        .ok();
        if let Some(tray) = &tray {
            let _ = tray.set_lang(openless_linux_host::LocalePref::from_tag(&locale).resolve());
        }
        Ok(Some(Self {
            backend: runtime.host().backend().clone(),
            runtime,
            control,
            _instance: instance,
            tray,
        }))
    }

    pub fn serve(
        self,
        sender: Sender<Message>,
        executor: tokio::runtime::Handle,
        pending_startup_minimize: Arc<std::sync::atomic::AtomicBool>,
    ) -> thread::JoinHandle<Result<()>> {
        let capture = self.control.shortcut_control();
        shortcut::bind(capture.clone());
        let overlay = overlay::start(self.backend.clone(), sender.clone(), executor.clone());
        thread::spawn(move || {
            let capture_requests = capture.attach();
            let _ownership = self._instance;
            let thread = thread::current();
            self.runtime.set_hotkey_waker(thread.clone());
            let mut events = self.backend.subscribe();
            let dirty = Arc::new(std::sync::atomic::AtomicBool::new(true));
            let refresh = dirty.clone();
            let watcher = executor.spawn(async move {
                loop {
                    match events.recv().await {
                        Err(EventRecvError::Closed) => break,
                        Err(EventRecvError::Lagged(_)) => {}
                        Ok(event)
                            if matches!(
                                event.kind,
                                BackendEventKind::PreferencesChanged(_)
                                    | BackendEventKind::StylePacksChanged(_)
                                    | BackendEventKind::MicrophoneDevicesChanged
                            ) => {}
                        _ => continue,
                    }
                    if !refresh.swap(true, std::sync::atomic::Ordering::AcqRel) {
                        thread.unpark();
                    }
                }
            });
            let mut x11 = X11HotkeyListener::start_if_applicable(
                &self.backend.get_preferences(),
                self.runtime.hotkeys_available(),
            );
            if let Some(listener) = &x11 {
                listener.set_waker(thread::current());
                self.control.set_x11_active(listener.is_active());
            }
            let shortcuts = self.control.global_shortcuts();
            shortcuts.set_waker(thread::current());
            let mut lease = openless_linux_control::native_control::ShortcutLease::default();
            let mut input_lease = None;
            let mut resume_x11 = false;
            let mut pressed = None;
            let note = Arc::new(tokio::sync::Mutex::new(()));
            while !sender.is_closed() {
                if self.control.is_stopping() {
                    let _ = sender.send_blocking(Message::Quit);
                    break;
                }
                let mut transition = false;
                let mut release = None;
                while let Ok(request) = capture_requests.try_recv() {
                    if !request.active && lease.release(request.owner) {
                        release = Some(request.reply);
                        break;
                    }
                    let result = if !request.active {
                        Ok(())
                    } else if lease.owner().is_some() {
                        lease.renew(request.owner)
                    } else if pressed.is_some() || self.backend.dictation_cancel_target().is_some()
                    {
                        Err("Release the dictation key and stop recording first".to_string())
                    } else {
                        openless_linux_host::shortcut_capture_lease()
                            .map_err(|e| e.to_string())
                            .and_then(|guard| {
                                shortcuts.suspend_for_capture().map_err(|e| e.to_string())?;
                                input_lease = guard;
                                resume_x11 = x11.is_some();
                                drop(x11.take());
                                self.control.set_x11_active(false);
                                lease.renew(request.owner)
                            })
                    };
                    let _ = request.reply.send(result);
                }
                let expired = lease.expired();
                if expired && let Some(id) = lease.owner() {
                    lease.release(id);
                }
                if release.is_some() || expired {
                    transition = true;
                    shortcuts.drain();
                    drop(input_lease.take());
                    let prefs = self.backend.get_preferences();
                    if std::mem::take(&mut resume_x11) {
                        x11 = X11HotkeyListener::start_if_applicable(&prefs, false);
                        if let Some(listener) = &x11 {
                            listener.set_waker(thread::current());
                            self.control.set_x11_active(listener.is_active());
                        }
                    }
                    // A lease may also end on blur or timeout. Neither is consent
                    // to display a new BindShortcuts dialog.
                    shortcuts.finish_capture();
                    if let Some(reply) = release {
                        let _ = reply.send(Ok(()));
                    }
                }
                let capturing = lease.owner().is_some();
                if !capturing && dirty.swap(false, std::sync::atomic::Ordering::AcqRel) {
                    let prefs = self.backend.get_preferences();
                    shortcuts.check_preferences(&prefs);
                    if let Some(listener) = &x11 {
                        listener.sync_preferences(&prefs);
                        self.control.set_x11_active(listener.is_active());
                    }
                    if let Some(tray) = &self.tray {
                        if let Ok(packs) =
                            self.backend.list_style_packs(&prefs.active_style_pack_id)
                        {
                            let choices = packs
                                .into_iter()
                                .filter(|pack| pack.enabled)
                                .map(|pack| openless_linux_host::TrayStyle {
                                    active: pack.id == prefs.active_style_pack_id,
                                    id: pack.id,
                                    name: pack.name,
                                })
                                .collect();
                            let _ = tray.set_styles(choices);
                        }
                        if let Ok(devices) =
                            executor.block_on(self.backend.services().platform.microphone_devices())
                        {
                            let choices = devices
                                .into_iter()
                                .map(|device| openless_linux_host::TrayMicrophone {
                                    selected: prefs.microphone_device_name == device.name,
                                    is_default: device.is_default,
                                    name: device.name,
                                })
                                .collect();
                            let _ = tray.set_microphones(choices);
                        }
                    }
                }
                let (launches, mut keys, mut errors) = self.runtime.drain_native_events();
                for intent in launches {
                    if let Err(error) =
                        executor.block_on(self.runtime.host().dispatch_launch_intent(intent))
                    {
                        errors.push(error);
                    }
                }
                if let Some(listener) = &x11 {
                    keys.extend(listener.drain());
                }
                keys.retain(|key| !shortcuts.owns(key));
                keys.extend(shortcuts.drain());
                // Never replay events buffered by Fcitx, XGrabKey or the portal across a lease.
                if capturing || transition {
                    keys.clear();
                }
                for event in keys {
                    match &event {
                        LinuxHotkeyEvent::DictationPressed { press_id, .. } => {
                            pressed = Some(*press_id)
                        }
                        LinuxHotkeyEvent::DictationReleased { press_id, .. }
                            if pressed == Some(*press_id) =>
                        {
                            pressed = None
                        }
                        _ => {}
                    }
                    match event {
                        LinuxHotkeyEvent::QuickNotePressed => {
                            let Ok(guard) = note.clone().try_lock_owned() else {
                                continue;
                            };
                            let backend = self.backend.clone();
                            let notify = sender.clone();
                            executor.spawn(async move {
                                let _guard = guard;
                                if let Err(error) = quick_note(&backend).await {
                                    let _ = notify.send(Message::Failure(error.to_string())).await;
                                }
                            });
                        }
                        LinuxHotkeyEvent::QaPressed => {
                            let _ = sender.send_blocking(Message::Host(HostAction::ShowQa));
                        }
                        LinuxHotkeyEvent::TranslationPressed { pressed: true, .. }
                            if self.backend.snapshot().dictation.session_id.is_some() =>
                        {
                            if let Some(target) = self.backend.dictation_translation_target()
                                && let Err(error) = self
                                    .backend
                                    .toggle_dictation_translation_for_session(target.session_id)
                            {
                                errors.push(error);
                            }
                        }
                        key => {
                            if let Err(error) =
                                executor.block_on(self.runtime.host().dispatch_hotkey_event(key))
                            {
                                errors.push(error);
                            }
                        }
                    }
                }
                for error in errors {
                    let _ = sender.send_blocking(Message::Failure(error.to_string()));
                }
                // Cancel before enqueueing, even if the UI channel is currently full.
                let dispatch = |message: Message| {
                    if matches!(
                        &message,
                        Message::Host(HostAction::ShowMain | HostAction::FocusMain)
                    ) {
                        pending_startup_minimize.store(false, std::sync::atomic::Ordering::Release);
                    }
                    let _ = sender.send_blocking(message);
                };
                self.runtime
                    .host_actions()
                    .drain(|action| dispatch(Message::Host(action)));
                if let Some(tray) = &self.tray {
                    tray.drain(|command| {
                        let message = match command {
                            TrayCommand::Quit => Message::Quit,
                            TrayCommand::ShowMain => Message::Host(HostAction::ShowMain),
                            TrayCommand::SelectStyle(id) => Message::ActivateStyle(id),
                            TrayCommand::ActivatePreviousStyle => Message::PreviousStyle,
                            TrayCommand::SelectMicrophone(name) => Message::Microphone(name),
                        };
                        dispatch(message);
                    });
                }
                // Fcitx wakes this thread directly. The tray and launcher only expose drain().
                thread::park_timeout(Duration::from_millis(200));
            }
            shortcuts.disable();
            drop(x11);
            watcher.abort();
            let _ = overlay.join();
            drop(self.control);
            executor.block_on(self.runtime.shutdown())?;
            Ok(())
        })
    }
}

async fn quick_note(backend: &OpenLessBackend) -> Result<()> {
    use openless_core::{
        DictationOutputTarget as Target, DictationPhase as Phase, DictationStartOptions,
        DictationStopOptions,
    };
    let state = backend.snapshot().dictation;
    match (state.phase, state.session_id) {
        (Phase::Starting | Phase::Recording, Some(id))
            if matches!(
                backend.dictation_output_target(),
                Some(Target::QuickNote | Target::Undecided)
            ) =>
        {
            backend
                .stop_dictation_session_with_options(
                    Some(id),
                    DictationStopOptions {
                        quick_note: Some(true),
                        ..Default::default()
                    },
                    None,
                )
                .await?;
        }
        (Phase::Idle, _) | (Phase::Completed | Phase::Failed | Phase::Cancelled, _) => {
            backend
                .start_dictation_with_options(DictationStartOptions {
                    insert_text: false,
                    output_target: Target::QuickNote,
                    ..Default::default()
                })
                .await?;
        }
        _ => {}
    }
    Ok(())
}
