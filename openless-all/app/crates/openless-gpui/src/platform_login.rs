//! Keep login registration local to this installation. Imported profiles must not
//! silently register another copy of the desktop application.
use crate::{Message, preferences::UiPreferences};
use anyhow::Result;
use async_channel::Sender;
use openless_core::{
    BackendEventKind, EventRecvError, OpenLessBackend, SettingsUpdateOptions,
    settings::NoopSettingsRuntime,
};
use std::{path::Path, sync::Arc};

#[cfg(target_os = "linux")]
fn configure(enabled: Option<bool>, minimized: bool) -> Result<bool> {
    let manager = openless_linux_host::AutostartManager::detect_gui()?;
    if let Some(enabled) = enabled {
        manager.set_enabled_with(enabled, minimized)?;
    }
    Ok(manager.is_enabled()?)
}

#[cfg(not(target_os = "linux"))]
fn configure(enabled: Option<bool>, _: bool) -> Result<bool> {
    openless_gpui_native::login::configure(enabled)
}

fn reflect(backend: &OpenLessBackend, expected: bool, actual: bool) -> Result<()> {
    if expected == actual {
        return Ok(());
    }
    let (mut prefs, revision) = backend.settings_snapshot();
    if prefs.launch_at_login != expected {
        return Ok(());
    }
    prefs.launch_at_login = actual;
    backend.update_settings(
        prefs,
        SettingsUpdateOptions::STRICT.at_revision(revision),
        &NoopSettingsRuntime,
    )?;
    Ok(())
}

pub fn install(
    dir: &Path,
    ui: &mut UiPreferences,
    backend: Arc<OpenLessBackend>,
    notifications: Sender<Message>,
) {
    let mut events = backend.subscribe();
    let prefs = backend.get_preferences();
    let mut enabled = prefs.launch_at_login;
    let mut minimized = prefs.start_minimized;
    let initial =
        (!ui.autostart_initialized && enabled && env!("OPENLESS_APP_ID") == "com.openless.app")
            .then_some(true);
    match configure(initial, minimized) {
        Ok(actual) => {
            if let Err(error) = reflect(&backend, enabled, actual) {
                let _ = notifications.try_send(Message::Failure(error.to_string()));
            }
            enabled = actual;
        }
        Err(error) if initial.is_none() => {
            // A development application may not be registered with Launch Services yet.
            eprintln!("OpenLess login item status: {error}");
            let _ = reflect(&backend, enabled, false);
            enabled = false;
        }
        Err(error) => {
            let _ = reflect(&backend, enabled, false);
            enabled = false;
            let _ = notifications.try_send(Message::Failure(error.to_string()));
        }
    }
    if !ui.autostart_initialized {
        ui.autostart_initialized = true;
        if let Err(error) = ui.save(dir) {
            let _ = notifications.try_send(Message::Failure(error));
        }
    }
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = notifications.closed() => break,
                event = events.recv() => match event {
                    Ok(event) => match event.kind {
                        BackendEventKind::PreferencesChanged(_) | BackendEventKind::CloudSyncRestoreCompleted(_) => (),
                        BackendEventKind::BackendStopping => break,
                        _ => continue,
                    },
                    Err(EventRecvError::Lagged(_)) => (),
                    Err(EventRecvError::Closed) => break,
                    Err(EventRecvError::Empty) => continue,
                }
            }
            let next = backend.get_preferences();
            let requested = next.launch_at_login;
            let rewrite = cfg!(target_os = "linux") && enabled && minimized != next.start_minimized;
            minimized = next.start_minimized;
            if requested == enabled && !rewrite {
                continue;
            }
            let result =
                tokio::task::spawn_blocking(move || configure(Some(requested), minimized)).await;
            match result
                .map_err(anyhow::Error::from)
                .and_then(|result| result)
            {
                Ok(actual) => enabled = actual,
                Err(error) => {
                    let _ = notifications
                        .send(Message::Failure(error.to_string()))
                        .await;
                }
            }
            if let Err(error) = reflect(&backend, requested, enabled) {
                let _ = notifications
                    .send(Message::Failure(error.to_string()))
                    .await;
            }
        }
    });
}

pub fn minimized(ui: &UiPreferences, backend: &OpenLessBackend, tray: bool) -> bool {
    if !tray
        || !ui.onboarding_completed
        || std::env::var("OPENLESS_SHOW_MAIN_ON_START").as_deref() == Ok("1")
        || std::env::args_os().any(|arg| arg == "--show")
    {
        return false;
    }
    let explicit = std::env::args_os().any(|arg| arg == "--minimized");
    #[cfg(target_os = "linux")]
    {
        // The XDG entry contains --minimized only for a background login. Manual
        // launcher invocations always present the window, including after upgrades.
        let _ = backend;
        explicit
    }
    #[cfg(not(target_os = "linux"))]
    {
        #[cfg(windows)]
        let login = std::env::args_os().any(|arg| arg == "--autostart");
        #[cfg(not(windows))]
        let login = true;
        (explicit || (login && backend.get_preferences().start_minimized))
            && !openless_gpui_native::login::permission_recovery_required()
    }
}
