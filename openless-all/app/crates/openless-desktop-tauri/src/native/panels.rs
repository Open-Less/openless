use super::{argument, dispatch, PlatformCommand};
use crate::commands::{self, CoordinatorOpsState, CoreState};
use openless_desktop_bridge::panels::Panels;
pub use openless_desktop_bridge::Panel;
use parking_lot::Mutex;
use serde_json::Value;
use std::path::PathBuf;
use tauri::{AppHandle, Manager, Runtime};

struct PanelHost {
    windows: Panels,
    fallback: Mutex<Option<(u64, String)>>,
}

pub(super) fn install(app: &AppHandle, path: PathBuf, locale: String, platform: PlatformCommand) {
    let runtime = tauri::async_runtime::handle().inner().clone();
    let handle = app.clone();
    let windows = Panels::new(
        runtime.clone(),
        path,
        locale,
        move |panel, command, args| {
            if command == "panel_disconnected" {
                let host = handle.state::<PanelHost>();
                if host.windows.pid(panel).is_some() {
                    return Ok(Value::Null);
                }
                let coord: CoordinatorOpsState<'_> = handle.state();
                match panel {
                    Panel::VoiceEdit => {
                        if let Some(active) = coord.voice_edit_session_snapshot() {
                            runtime.block_on(
                                coord.cancel_voice_edit_session(Some(active.session_id)),
                            )?;
                        }
                    }
                    Panel::InsertFallback => {
                        host.fallback.lock().take();
                        coord.dismiss_insert_fallback_card();
                    }
                    Panel::Vocabulary => coord.refresh_vocab_suggestion_presentation(false),
                    Panel::SelectionIntent => {
                        return platform(&handle, "selection_voice_disconnected", args)
                    }
                    Panel::Ask => return platform(&handle, "ask_panel_disconnected", args),
                    _ => {}
                }
                return Ok(Value::Null);
            }
            match panel {
                Panel::SelectionIntent | Panel::Ask => platform(&handle, command, args),
                Panel::InsertFallback => {
                    let host = handle.state::<PanelHost>();
                    let id: u64 = argument(args, "presentationId")?;
                    let text = {
                        let fallback = host.fallback.lock();
                        let Some((_, text)) =
                            fallback.as_ref().filter(|(current, _)| *current == id)
                        else {
                            return Err("The insertion result has changed".into());
                        };
                        text.clone()
                    };
                    if command == "copy_insert_fallback" {
                        runtime.block_on(commands::copy_text_to_clipboard(text))?;
                    } else {
                        let coord: CoordinatorOpsState<'_> = handle.state();
                        coord.dismiss_insert_fallback_card();
                    }
                    Ok(Value::Null)
                }
                Panel::Vocabulary if command == "dismiss_vocab_suggestions" => {
                    let core: CoreState<'_> = handle.state();
                    let ids: Vec<String> = argument(args, "ids")?;
                    if core
                        .pending_corrections()
                        .iter()
                        .all(|item| ids.contains(&item.id))
                    {
                        commands::dismiss_vocab_suggestions(core, handle.state());
                    }
                    Ok(Value::Null)
                }
                _ => runtime.block_on(dispatch(&handle, command, args)),
            }
        },
    );
    app.manage(PanelHost {
        windows,
        fallback: Mutex::new(None),
    });
}

pub fn show<R: Runtime>(app: &AppHandle<R>, panel: Panel, payload: Value) -> bool {
    let Some(host) = app.try_state::<PanelHost>() else {
        return false;
    };
    let core: CoreState<'_> = app.state();
    let theme = serde_json::to_value(core.get_preferences().theme_mode).unwrap_or_default();
    if panel == Panel::InsertFallback {
        let (Some(id), Some(text)) = (payload["presentationId"].as_u64(), payload["text"].as_str())
        else {
            return false;
        };
        *host.fallback.lock() = Some((id, text.to_owned()));
    }
    match host
        .windows
        .show(panel, theme.as_str().unwrap_or("system").into(), payload)
    {
        Ok(_) => true,
        Err(error) => {
            if panel == Panel::InsertFallback {
                host.fallback.lock().take();
            }
            log::warn!("Opening the native {panel:?} panel failed: {error}");
            false
        }
    }
}

pub fn hide<R: Runtime>(app: &AppHandle<R>, panel: Panel) -> bool {
    let Some(host) = app.try_state::<PanelHost>() else {
        return false;
    };
    if panel == Panel::InsertFallback {
        host.fallback.lock().take();
    }
    host.windows.hide(panel)
}

pub fn event<R: Runtime>(app: &AppHandle<R>, panel: Panel, name: &str, payload: Value) -> bool {
    app.try_state::<PanelHost>()
        .is_some_and(|host| host.windows.event(panel, name, payload))
}

pub fn pid<R: Runtime>(app: &AppHandle<R>, panel: Panel) -> Option<u32> {
    app.try_state::<PanelHost>()?.windows.pid(panel)
}

pub(super) fn stop(app: &AppHandle) {
    if let Some(host) = app.try_state::<PanelHost>() {
        host.windows.stop();
        host.fallback.lock().take();
    }
}
