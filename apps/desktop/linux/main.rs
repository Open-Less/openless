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
    fn silent_start(&self, _: &openless_core::UserPreferences) -> bool {
        std::env::args_os().any(|arg| arg == "--minimized")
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
                let result = openless_linux_host::fcitx5_surrounding_text()?;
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
        let state_dir = openless_linux_runtime::state_dir()
            .ok_or_else(|| anyhow::anyhow!("XDG state directory unavailable"))?;
        openless_linux_host::export_error_logs(&state_dir, destination)
            .map_err(|e| anyhow::anyhow!("{e}"))
    }
    fn reveal_file(&self, path: &std::path::Path) -> anyhow::Result<()> {
        Ok(openless_desktop_host::external_url::reveal_file(path)?)
    }

    fn play(
        &self,
        source: openless_ui::PlaybackSource,
        state: Arc<openless_ui::Transport>,
    ) -> anyhow::Result<()> {
        openless_desktop_audio::playback::play(source, state)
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
    fn reference_feedback(&self, id: openless_core::SessionId) -> (u32, Option<String>) {
        let status = openless_linux_host::dictation_references::feedback(id);
        (status.count, status.notice)
    }
    fn stop(&self) {
        self.0.quit();
    }
}

fn render(
    session: DesktopSession,
    mut events: tokio::sync::mpsc::Receiver<DesktopEvent>,
) -> anyhow::Result<()> {
    let (messages, inbox) = async_channel::bounded(256);
    let initial = session.initial_intent;
    let send = messages.clone();
    let session_headless = session.is_headless();
    let bridge = tokio::spawn(async move {
        while let Some(event) = events.recv().await {
            let message =
                match event {
                    DesktopEvent::Window(request) => HostMessage::Window(request),
                    DesktopEvent::Action(openless_core::HostAction::OpenSystemSettings(pane)) => {
                        let notify = send.clone();
                        let linux_pane = pane.as_linux_name().to_string();
                        tokio::spawn(async move {
                            if let Err(error) = openless_linux_host::open_permission_settings_async(
                                linux_pane,
                                session_headless,
                            )
                            .await
                            {
                                let _ = notify
                                    .send(HostMessage::Action(openless_core::HostAction::Notify(
                                        error.message,
                                    )))
                                    .await;
                            }
                        });
                        continue;
                    }
                    DesktopEvent::Action(openless_core::HostAction::OpenExternalUrl(url)) => {
                        // Native terminal sink on Linux (never forwarded back to UI inbox).
                        let notify = send.clone();
                        tokio::spawn(async move {
                            let opened = tokio::task::spawn_blocking(move || {
                                openless_linux_host::open_external(&url)
                            })
                            .await;
                            let message = match opened {
                                Ok(Ok(())) => None,
                                Ok(Err(error)) => Some(error.to_string()),
                                Err(error) => Some(error.to_string()),
                            };
                            if let Some(message) = message {
                                let _ = notify
                                    .send(HostMessage::Action(openless_core::HostAction::Notify(message)))
                                    .await;
                            }
                        });
                        continue;
                    }
                    DesktopEvent::Action(openless_core::HostAction::RevealPath(path)) => {
                        tokio::task::spawn_blocking(move || {
                            let _ = openless_desktop_host::external_url::reveal_file(&path);
                        });
                        continue;
                    }
                    DesktopEvent::Action(action) => HostMessage::Action(action),
                    DesktopEvent::Command(intent) => HostMessage::Command(intent),
                    DesktopEvent::TypographyChanged(value) => HostMessage::TypographyChanged(value),
                    DesktopEvent::UsageChanged => HostMessage::UsageChanged,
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
    let result = openless_ui::run(
        Desktop {
            core: session.core.clone(),
            platform: Arc::new(Linux(session, uuid::Uuid::new_v4())),
            messages,
            inbox,
        },
        initial,
    );
    bridge.abort();
    result
}

fn main() {
    openless_core::startup::begin();
    openless_linux_runtime::run(Some(render));
}
