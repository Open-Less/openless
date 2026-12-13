mod overlay;

use std::{path::PathBuf, sync::Arc, thread, time::Duration};

use anyhow::{Context, Result};
use async_channel::Sender;
use openless_core::{BackendConfig, OpenLessBackend, ports::HostAction};
use openless_linux_host::{
    Fcitx5HotkeyListener, LinuxBackendBuilder, LinuxCapabilitySnapshot, LinuxHostActions,
    LinuxLaunchIntent, LinuxNativeRuntime, LinuxTextInserter, LinuxTray, SingleInstanceBroker,
    SingleInstanceRole, TextAccess, TrayCommand, X11HotkeyListener,
};

use crate::Message;
use openless_core::{BackendEventKind, EventRecvError};
use openless_linux_control::native_control::{InstanceGuard, NativeControl, claim_single_instance};

pub fn data_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("OPENLESS_DATA_DIR") {
        return Ok(dir.into());
    }
    let base = match std::env::var_os("XDG_DATA_HOME") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("HOME").context("HOME")?).join(".local/share"),
    };
    anyhow::ensure!(
        openless_linux_host::INSTALL_DIRECTORY == env!("OPENLESS_DATA_DIR_NAME")
            && openless_linux_host::INSTALL_ID == env!("OPENLESS_APP_ID"),
        "Linux host and GPUI build identities differ"
    );
    Ok(base.join(env!("OPENLESS_DATA_DIR_NAME")))
}

pub struct Host {
    pub backend: Arc<OpenLessBackend>,
    runtime: LinuxNativeRuntime,
    control: NativeControl,
    _instance: InstanceGuard,
    tray: Option<LinuxTray>,
}

impl Host {
    pub fn tray_available(&self) -> bool {
        self.tray.is_some()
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
        if let LinuxLaunchIntent::Cli(_) = &intent {
            executor.block_on(runtime.host().dispatch_launch_intent(intent))?;
        }
        Ok(Some(Self {
            backend: runtime.host().backend().clone(),
            runtime,
            control,
            _instance: instance,
            tray: LinuxTray::start().ok(),
        }))
    }

    pub fn serve(
        self,
        sender: Sender<Message>,
        executor: tokio::runtime::Handle,
    ) -> thread::JoinHandle<()> {
        let overlay = overlay::start(self.backend.clone(), sender.clone(), executor.clone());
        thread::spawn(move || {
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
            let x11 = X11HotkeyListener::start_if_applicable(
                &self.backend.get_preferences(),
                self.runtime.hotkeys_available(),
            );
            if let Some(listener) = &x11 {
                listener.set_waker(thread::current());
                self.control.set_x11_active(listener.is_active());
            }
            while !sender.is_closed() {
                if self.control.is_stopping() {
                    let _ = sender.send_blocking(Message::Quit);
                    break;
                }
                if dirty.swap(false, std::sync::atomic::Ordering::AcqRel) {
                    let prefs = self.backend.get_preferences();
                    if let Some(listener) = &x11 {
                        listener.sync_preferences(&prefs);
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
                let result = executor.block_on(self.runtime.pump());
                for error in result.errors {
                    let _ = sender.send_blocking(Message::Failure(error.to_string()));
                }
                if let Some(listener) = &x11 {
                    for event in listener.drain() {
                        if let Err(error) =
                            executor.block_on(self.runtime.host().dispatch_hotkey_event(event))
                        {
                            let _ = sender.send_blocking(Message::Failure(error.to_string()));
                        }
                    }
                }
                self.runtime.host_actions().drain(|action| {
                    let _ = sender.send_blocking(Message::Host(action));
                });
                if let Some(tray) = &self.tray {
                    tray.drain(|command| {
                        let message = match command {
                            TrayCommand::Quit => Message::Quit,
                            TrayCommand::ShowMain => Message::Host(HostAction::ShowMain),
                            TrayCommand::SelectStyle(id) => Message::ActivateStyle(id),
                            TrayCommand::ActivatePreviousStyle => Message::PreviousStyle,
                            TrayCommand::SelectMicrophone(name) => Message::Microphone(name),
                        };
                        let _ = sender.send_blocking(message);
                    });
                }
                // Fcitx wakes this thread directly. The tray and launcher only expose drain().
                thread::park_timeout(Duration::from_millis(200));
            }
            drop(x11);
            watcher.abort();
            let _ = overlay.join();
            drop(self.control);
            if let Err(error) = executor.block_on(self.runtime.shutdown()) {
                eprintln!("OpenLess shutdown failed: {error}");
            }
        })
    }
}
