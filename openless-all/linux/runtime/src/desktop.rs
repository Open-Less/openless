use crate::{lifecycle, Host};
use openless_core::{OpenLessBackend, SettingsRuntime};
use std::sync::Arc;
use tokio::{runtime::Runtime, sync::mpsc};

pub enum DesktopEvent {
    Window(openless_core::ports::WindowRequest),
    Action(openless_core::HostAction),
    Command(openless_core::CliIntent),
    UsageChanged,
    TrayUnavailable,
    Refresh,
    VoiceEdit,
    SelectionPressed(std::time::Instant),
    HideVoiceEdit,
    Quit,
}

pub type Renderer = fn(DesktopSession, mpsc::Receiver<DesktopEvent>) -> anyhow::Result<()>;

#[derive(Clone)]
pub struct DesktopSession {
    pub core: Arc<OpenLessBackend>,
    pub settings: Arc<dyn SettingsRuntime>,
    host: Arc<Host>,
}

impl DesktopSession {
    pub fn ask(&self) -> Option<Arc<openless_ask_host::native::NativeAsk>> {
        self.host.ask.as_ref().map(|host| host.gui.clone())
    }

    pub fn can_undo_edit(&self, id: openless_core::SessionId) -> bool {
        self.host.voice_edit.can_undo(id)
    }

    pub fn arm_selection_edit(&self) -> anyhow::Result<()> {
        let prefs = self.core.get_preferences();
        anyhow::ensure!(
            prefs.voice_edit_enabled
                && prefs
                    .selection_polish_hotkey
                    .as_ref()
                    .is_some_and(|key| !key.is_unassigned()),
            "Configure the selection shortcut before editing"
        );
        anyhow::ensure!(
            !openless_linux_host::session_lifecycle::capture_blocked(),
            "Login session is suspended"
        );
        self.host.voice_edit.arm();
        Ok(())
    }

    pub async fn edit_snapshot(&self) -> Option<openless_core::VoiceEditSnapshot> {
        self.host.voice_edit.snapshot().await
    }
    pub async fn start_edit(
        &self,
        record: bool,
    ) -> anyhow::Result<openless_core::VoiceEditSnapshot> {
        anyhow::ensure!(
            !openless_linux_host::session_lifecycle::capture_blocked(),
            "Login session is suspended"
        );
        crate::hotkeys::stop_monitor(&self.host.mic_monitor);
        self.host
            .voice_edit
            .start_full_field(&self.core, self.host.text_access.clone(), record)
            .await
            .map_err(anyhow::Error::msg)
    }
    pub async fn edit_action(
        &self,
        command: &str,
        id: openless_core::SessionId,
    ) -> anyhow::Result<openless_core::VoiceEditSnapshot> {
        if command != "cancel_voice_edit_session" {
            anyhow::ensure!(
                !openless_linux_host::session_lifecycle::capture_blocked(),
                "Login session is suspended"
            );
        }
        if command == "start_voice_edit_instruction" {
            crate::hotkeys::stop_monitor(&self.host.mic_monitor);
        }
        Ok(self
            .host
            .voice_edit
            .action(&self.core, command, &id.to_string())
            .await?)
    }

    pub fn input_status(&self, change: Option<(&str, bool)>) -> Result<serde_json::Value, String> {
        if let Some((feature, enable)) = change {
            let command = match (feature, enable) {
                ("global", true) => "enable_linux_global_shortcuts",
                ("global", false) => "disable_linux_global_shortcuts",
                ("text", true) => "enable_linux_text_access",
                ("text", false) => "disable_linux_text_access",
                ("portal", true) => "enable_linux_remote_desktop",
                ("portal", false) => "disable_linux_remote_desktop",
                ("ibus", true) => "enable_linux_ibus",
                ("ibus", false) => "disable_linux_ibus",
                _ => return Err("Unknown input feature".into()),
            };
            crate::dispatch(&self.host, command, &serde_json::Value::Null)?;
        }
        self.host
            .global_shortcuts
            .check_preferences(&self.core.get_preferences());
        let mut status = openless_linux_host::input_status(
            &self.host.text_access,
            &self.host.global_shortcuts,
        );
        status["x11"] = serde_json::json!({
            "enabled": self.host.x11_hotkeys_active.load(std::sync::atomic::Ordering::Acquire),
        });
        let priority = self.core.get_preferences().linux_insertion_backend_priority;
        let recommended = priority.into_iter().find_map(|backend| {
            let id = match backend {
                openless_core::LinuxInsertionBackend::Fcitx5 => "fcitx5",
                openless_core::LinuxInsertionBackend::RemoteDesktop => "remoteDesktopKeyboard",
                openless_core::LinuxInsertionBackend::AtSpi => "atspi",
                openless_core::LinuxInsertionBackend::Ibus => "ibusEngine",
                openless_core::LinuxInsertionBackend::SyntheticCtrlV => "syntheticCtrlV",
            };
            (status["insertion"][id]["available"] == true).then_some(id)
        });
        status["insertion"]["recommendedInsertion"] = serde_json::json!(recommended);
        Ok(status)
    }
    pub fn monitor(
        &self,
        device: Option<String>,
        level: Arc<std::sync::atomic::AtomicU32>,
        renewal: std::sync::mpsc::Receiver<()>,
    ) -> anyhow::Result<()> {
        let slot = &self.host.mic_monitor;
        {
            let mut current = slot.lock().unwrap();
            anyhow::ensure!(
                self.core.snapshot().dictation.session_id.is_none(),
                "Microphone busy"
            );
            drop(current.take());
            *current = Some(openless_linux_host::MicrophoneMonitor::start(
                device,
                move |value| level.store(value.to_bits(), std::sync::atomic::Ordering::Relaxed),
            )?);
        }
        while renewal
            .recv_timeout(std::time::Duration::from_secs(3))
            .is_ok()
        {
            if !slot
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|meter| meter.renew())
            {
                break;
            }
        }
        crate::hotkeys::stop_monitor(slot);
        Ok(())
    }
    pub fn capture_shortcuts(&self, active: bool, owner: uuid::Uuid) -> Result<(), String> {
        self.host.shortcut_recording_active.set(active, owner)
    }

    pub fn quit(&self) {
        self.host.shutdown.request();
    }
}

pub(super) fn run(
    host: Arc<Host>,
    runtime: &Runtime,
    signals: Option<lifecycle::Signals>,
    render: Renderer,
    events: mpsc::Receiver<DesktopEvent>,
) -> bool {
    let (Some(core), Some(settings)) = (&host.backend, &host.settings_runtime) else {
        log::error!("Desktop could not open the Linux application services");
        host.shutdown.request();
        runtime.block_on(lifecycle::wait_and_shutdown(host, signals));
        return false;
    };
    let session = DesktopSession {
        core: core.clone(),
        settings: settings.clone(),
        host: host.clone(),
    };
    let cleanup = runtime.spawn(lifecycle::wait_and_shutdown(host.clone(), signals));
    let launched = {
        let _entered = runtime.enter();
        render(session, events)
    };
    host.shutdown.request();
    if let Err(error) = &launched {
        log::error!("Desktop: {error:#}");
    }
    runtime.block_on(cleanup).unwrap_or(false) && launched.is_ok()
}
