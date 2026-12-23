#[path = "../src/output.rs"]
mod output;
use openless_core::{
    BackendError, SettingsEffectFailure, SettingsEffectPlan, SettingsEffectReceipt, SettingsRuntime,
};
use openless_linux_runtime::{DesktopEvent, DesktopSession};
use openless_ui::{Desktop, HostMessage, Platform};
use std::sync::Arc;

struct Linux(DesktopSession, uuid::Uuid);

impl SettingsRuntime for Linux {
    fn prepare(
        &self,
        plan: &SettingsEffectPlan,
    ) -> Result<SettingsEffectReceipt, SettingsEffectFailure> {
        self.0.settings.prepare(plan)
    }
    fn commit(
        &self,
        plan: &SettingsEffectPlan,
        receipt: &mut SettingsEffectReceipt,
    ) -> Result<(), SettingsEffectFailure> {
        self.0.settings.commit(plan, receipt)
    }
    fn restore(
        &self,
        plan: &SettingsEffectPlan,
        receipt: &SettingsEffectReceipt,
    ) -> Result<(), BackendError> {
        self.0.settings.restore(plan, receipt)
    }
}

impl Platform for Linux {
    fn copy_fallback(&self, text: &str) -> anyhow::Result<()> {
        openless_linux_host::copy_to_system_clipboard(text)?;
        Ok(())
    }

    fn app_icons(
        &self,
        apps: Vec<openless_core::app_style_routing::InputApp>,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = std::collections::BTreeMap<String, String>> + Send>,
    > {
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                openless_linux_runtime::app_icons(apps.into_iter().map(|v| v.id))
            })
            .await
            .unwrap_or_default()
        })
    }
    fn silent_start(&self, prefs: &openless_core::UserPreferences) -> bool {
        // Honor the persisted "start minimized" preference as well as the
        // --minimized flag the autostart entry passes. The old code only
        // checked argv, so enabling the switch without a fresh autostart
        // entry (or a manual launch carrying the preference) still popped
        // the main window. Require onboarding to be finished so a
        // first-run user still sees the guide, mirroring macOS/Windows.
        let requested = prefs.start_minimized
            || std::env::args_os().any(|arg| arg == "--minimized");
        requested
            && openless_ui::onboarding_complete(self.0.core.data_dir())
    }
    fn preferences_changed(&self) {
        let minimized = self.0.core.get_preferences().start_minimized;
        if let Ok(manager) = openless_linux_host::AutostartManager::detect_gui()
            && manager.is_enabled().unwrap_or(false)
            && let Err(error) = manager.sync_minimized(minimized)
        {
            eprintln!("[linux] update autostart minimized flag failed: {error}");
        }
    }
    fn linux_input(&self, action: Option<(&str, bool)>) -> anyhow::Result<serde_json::Value> {
        self.0.input_status(action).map_err(anyhow::Error::msg)
    }
    fn cursor_context(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = anyhow::Result<serde_json::Value>> + Send>,
    > {
        Box::pin(async move {
            tokio::task::spawn_blocking(|| {
                let start = std::time::Instant::now();
                let result = openless_linux_host::cursor_context_surrounding_text()?;
                let elapsed = start.elapsed().as_millis();
                Ok(match result {
                    Some(value) => serde_json::json!({
                        "status": "ok", "appName": value.program,
                        "window": { "text": value.text, "cursor": value.cursor },
                        "elapsedMs": elapsed
                    }),
                    None => serde_json::json!({ "status": "unsupported", "elapsedMs": elapsed }),
                })
            })
            .await?
        })
    }
    fn export_log(&self, destination: &std::path::Path) -> anyhow::Result<()> {
        openless_linux_host::export_error_logs(self.0.core.data_dir(), destination)
            .map_err(|e| anyhow::anyhow!("{e}"))
    }
    fn play(
        &self,
        path: std::path::PathBuf,
        state: Arc<openless_ui::Transport>,
    ) -> anyhow::Result<()> {
        output::play(path, state)
    }

    fn capture_shortcuts(&self, active: bool) -> anyhow::Result<()> {
        self.0
            .capture_shortcuts(active, self.1)
            .map_err(anyhow::Error::msg)
    }
    fn monitor(&self, preview: openless_ui::MicrophonePreview) -> anyhow::Result<()> {
        self.0
            .monitor(preview.device, preview.level, preview.renewal)
    }
    fn preview_cue(&self) {
        openless_linux_host::play_cue_start();
    }
    fn recording(&self, active: bool, cue: bool) {
        if active && cue {
            openless_linux_host::play_cue_start();
        } else if !active {
            openless_linux_host::play_cue_stop();
        }
    }
    fn reference_feedback(&self, id: openless_core::SessionId) -> (u32, Option<String>) {
        let status = openless_linux_host::dictation_references::feedback(id);
        (status.count, status.notice)
    }
    fn poll_offline_caption(&self, id: openless_core::SessionId) -> Option<String> {
        openless_linux_host::local_asr::poll_offline_caption(id)
    }
    fn insertion_sent(&self, id: openless_core::SessionId) -> bool {
        openless_linux_host::insertion_sent_for(id)
    }
    fn stop(&self) {
        self.0.quit();
    }
}

fn render(
    session: DesktopSession,
    mut events: tokio::sync::mpsc::Receiver<DesktopEvent>,
) -> anyhow::Result<()> {
    openless_linux_host::overlay_backend_priority()
        .set(&session.core.get_preferences().linux_overlay_backend_priority);
    // GPUI calls this only on a Wayland connection with layer-shell available.
    let _ = gpui::WAYLAND_USE_LAYER_SHELL.set(|| {
        use openless_core::LinuxOverlayBackend::*;
        openless_linux_host::overlay_backend_priority()
            .get()
            .into_iter()
            .find(|backend| *backend != X11Popup)
            != Some(WaylandXdgToplevel)
    });
    let (messages, inbox) = async_channel::bounded(256);
    if let Some(intent) = openless_core::parse_cli_intent(&std::env::args().collect::<Vec<_>>()) {
        messages
            .try_send(HostMessage::Command(intent))
            .map_err(|_| anyhow::anyhow!("Desktop inbox closed"))?;
    }
    let send = messages.clone();
    let bridge = tokio::spawn(async move {
        while let Some(event) = events.recv().await {
            let message =
                match event {
                    DesktopEvent::Window(request) => HostMessage::Window(request),
                    DesktopEvent::Action(action) => HostMessage::Action(action),
                    DesktopEvent::Command(intent) => HostMessage::Command(intent),
                    DesktopEvent::Refresh => HostMessage::Refresh,
                    DesktopEvent::UsageChanged => HostMessage::UsageChanged,
                    DesktopEvent::TrayUnavailable => HostMessage::TrayUnavailable,
                    DesktopEvent::SelectionPressed(at) => HostMessage::SelectionEdge(
                        openless_core::SelectionVoiceHotkeyEdge::Pressed { at },
                    ),
                    DesktopEvent::VoiceEdit | DesktopEvent::HideVoiceEdit => continue,
                    DesktopEvent::Quit => HostMessage::Quit,
                };
            if send.send(message).await.is_err() {
                break;
            }
        }
    });
    let result = openless_ui::run(Desktop {
        core: session.core.clone(),
        platform: Arc::new(Linux(session, uuid::Uuid::new_v4())),
        messages,
        inbox,
    });
    bridge.abort();
    result
}

fn main() {
    openless_ui::startup::begin();
    match std::env::args().nth(1).as_deref() {
        Some("--version") => {
            println!("OpenLess {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some("--help" | "-h") => {
            println!(
                "Usage: openless [--minimized | --headless | --toggle-dictation | --cancel-dictation | --toggle-qa] [--backend GROUP=ID[,ID]]...\n       openless ctl --help\nGroups: insertion, selection, active_app, overlay, clipboard, mute, device_watch\nExample: openless --backend insertion=fcitx5,atSpi --backend mute=wpctl"
            );
            return;
        }
        _ => {}
    }
    openless_linux_runtime::run(Some(render));
}
