use super::{argument, dispatch, PlatformCommand};
use crate::commands::{self, CoordinatorOpsState, CoreState};
use futures_util::FutureExt;
use openless_core::{
    shared_types::{CapsuleDisplayMode, VocabularySuggestionPosition},
    SessionId,
};
use openless_desktop_bridge::panels::Panels;
pub use openless_desktop_bridge::Panel;
use openless_tauri_shared::vocab_card_placement::{place_card, Rect, Screen};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::{collections::HashMap, path::PathBuf};
use tauri::{AppHandle, Manager, Runtime};

struct Fallback {
    generation: u64,
    id: u64,
    text: String,
}

#[derive(Default)]
struct Cards {
    fallback: Option<Fallback>,
    vocabulary: Option<u64>,
    suggestion_ids: Vec<String>,
    anchored: bool,
    deferred: bool,
}

struct PanelHost {
    windows: Panels,
    cards: Mutex<Cards>,
    sessions: Mutex<HashMap<Panel, (u64, SessionId)>>,
}

fn presented_session<R: Runtime>(app: &AppHandle<R>, panel: Panel) -> Option<SessionId> {
    match panel {
        Panel::VoiceEdit => {
            let coord: CoordinatorOpsState<'_> = app.state();
            coord
                .voice_edit_session_snapshot()
                .map(|snapshot| snapshot.session_id)
        }
        Panel::SelectionIntent => {
            // The Core snapshot reads an in-memory lock. Never block the UI
            // thread if another implementation needs an asynchronous read.
            let core: CoreState<'_> = app.state();
            core.services()
                .selection_voice
                .snapshot()
                .now_or_never()?
                .ok()?
                .intent_prompt
                .map(|prompt| prompt.session_id)
        }
        _ => None,
    }
}

// Presentation changes are made on the coordinator's UI thread. Recheck ownership
// there, including after the bridge has already reaped a disconnected process.
fn on_card_thread(
    app: &AppHandle,
    action: impl FnOnce(&AppHandle, &PanelHost) + Send + 'static,
) -> Result<(), String> {
    let handle = app.clone();
    app.run_on_main_thread(move || {
        if let Some(host) = handle.try_state::<PanelHost>() {
            action(&handle, &host);
        }
    })
    .map_err(|error| error.to_string())
}

fn disconnect(
    app: &AppHandle,
    panel: Panel,
    generation: u64,
    args: &Value,
    platform: PlatformCommand,
) -> Result<Value, String> {
    let host = app.state::<PanelHost>();
    if !host.windows.owns(panel, generation) {
        return Ok(Value::Null);
    }
    match panel {
        Panel::VoiceEdit | Panel::SelectionIntent => {
            let id = {
                let mut sessions = host.sessions.lock();
                if !sessions
                    .get(&panel)
                    .is_some_and(|(owner, _)| *owner == generation)
                {
                    return Ok(Value::Null);
                }
                sessions.remove(&panel).map(|(_, id)| id)
            };
            if let Some(id) = id.filter(|_| host.windows.owns(panel, generation)) {
                if panel == Panel::VoiceEdit {
                    let coord: CoordinatorOpsState<'_> = app.state();
                    tauri::async_runtime::block_on(coord.cancel_voice_edit_session(Some(id)))?;
                } else {
                    let core: CoreState<'_> = app.state();
                    tauri::async_runtime::block_on(
                        core.services().selection_voice.cancel(Some(id)),
                    )
                    .map_err(|error| error.message)?;
                }
            }
        }
        Panel::InsertFallback | Panel::Vocabulary => on_card_thread(app, move |app, host| {
            let coord: CoordinatorOpsState<'_> = app.state();
            let cards = host.cards.lock();
            let current = if panel == Panel::InsertFallback {
                cards
                    .fallback
                    .as_ref()
                    .is_some_and(|card| card.generation == generation)
            } else {
                cards.vocabulary == Some(generation)
            };
            let ids = cards.suggestion_ids.clone();
            drop(cards);
            if !current || host.windows.generation(panel).is_some() {
                return;
            }
            if panel == Panel::InsertFallback {
                coord.dismiss_insert_fallback_card();
            } else {
                let core: CoreState<'_> = app.state();
                // A broken helper must not respawn indefinitely. Only discard the
                // suggestions owned by this presentation, never a newer batch.
                for id in ids {
                    core.reject_pending_correction(&id);
                }
                coord.refresh_vocab_suggestion_presentation(!core.pending_corrections().is_empty());
            }
        })?,
        Panel::Ask => return platform(app, "ask_panel_disconnected", args),
        _ => {}
    }
    Ok(Value::Null)
}

pub(super) fn install(app: &AppHandle, path: PathBuf, locale: String, platform: PlatformCommand) {
    let runtime = tauri::async_runtime::handle().inner().clone();
    let handle = app.clone();
    let windows = Panels::new_scoped(
        runtime.clone(),
        path,
        locale,
        move |panel, generation, command, args| {
            if command == "panel_disconnected" {
                return disconnect(&handle, panel, generation, args, platform);
            }
            let host = handle.state::<PanelHost>();
            if host.windows.generation(panel) != Some(generation) {
                return Err("Panel closed".into());
            }
            match panel {
                Panel::Ask => platform(&handle, command, args),
                Panel::SelectionIntent | Panel::VoiceEdit => {
                    let data = if panel == Panel::SelectionIntent {
                        platform(&handle, command, args)?
                    } else {
                        runtime.block_on(dispatch(&handle, command, args))?
                    };
                    if let Ok(id) = argument::<SessionId>(&data, "sessionId") {
                        let current = presented_session(&handle, panel);
                        let mut sessions = host.sessions.lock();
                        if host.windows.generation(panel) == Some(generation) && current == Some(id)
                        {
                            sessions.insert(panel, (generation, id));
                        }
                    }
                    Ok(data)
                }
                Panel::InsertFallback => {
                    let id: u64 = argument(args, "presentationId")?;
                    let text = host
                        .cards
                        .lock()
                        .fallback
                        .as_ref()
                        .filter(|card| card.generation == generation && card.id == id)
                        .map(|card| card.text.clone())
                        .ok_or("The insertion result has changed")?;
                    if command == "copy_insert_fallback" {
                        runtime.block_on(commands::copy_text_to_clipboard(text))?;
                    } else {
                        on_card_thread(&handle, move |app, host| {
                            let current =
                                host.cards.lock().fallback.as_ref().is_some_and(|card| {
                                    card.generation == generation && card.id == id
                                });
                            if current {
                                let coord: CoordinatorOpsState<'_> = app.state();
                                coord.dismiss_insert_fallback_card();
                            }
                        })?;
                    }
                    Ok(Value::Null)
                }
                Panel::Vocabulary if command == "dismiss_vocab_suggestions" => {
                    let ids: Vec<String> = argument(args, "ids")?;
                    on_card_thread(&handle, move |app, host| {
                        if host.cards.lock().vocabulary != Some(generation) {
                            return;
                        }
                        let core: CoreState<'_> = app.state();
                        if core
                            .pending_corrections()
                            .iter()
                            .all(|item| ids.contains(&item.id))
                        {
                            commands::dismiss_vocab_suggestions(core, app.state());
                        }
                    })?;
                    Ok(Value::Null)
                }
                _ => runtime.block_on(dispatch(&handle, command, args)),
            }
        },
    );
    app.manage(PanelHost {
        windows,
        cards: Mutex::default(),
        sessions: Mutex::default(),
    });
}

fn screen<R: Runtime>(app: &AppHandle<R>, mode: CapsuleDisplayMode) -> Option<Screen> {
    let monitor = if mode == CapsuleDisplayMode::PrimaryScreen {
        app.primary_monitor().ok().flatten()
    } else {
        app.get_webview_window("capsule")
            .and_then(|window| window.current_monitor().ok().flatten())
            .or_else(|| {
                app.cursor_position()
                    .ok()
                    .and_then(|pos| app.monitor_from_point(pos.x, pos.y).ok().flatten())
            })
    }
    .or_else(|| app.primary_monitor().ok().flatten())?;
    let work = monitor.work_area();
    let rect = |pos: &tauri::PhysicalPosition<i32>, size: &tauri::PhysicalSize<u32>| {
        Rect::from_xywh(
            pos.x.into(),
            pos.y.into(),
            size.width.into(),
            size.height.into(),
        )
    };
    Some(Screen {
        bounds: rect(monitor.position(), monitor.size())?,
        work: rect(&work.position, &work.size)?,
        scale: monitor.scale_factor(),
    })
}

fn card_layout(screen: Screen, panel: Panel, count: usize) -> Option<Value> {
    let scale = screen.scale;
    let work = screen.work;
    let (width, height) = if panel == Panel::Vocabulary {
        (320.0, 72.0 + 36.0 * count.clamp(1, 6) as f64)
    } else {
        (360.0, 260.0)
    };
    let placed = place_card(screen, None, width, height, 24.0)?;
    let left = if panel == Panel::Vocabulary {
        placed.x
    } else {
        work.left + (work.right - work.left - placed.width as i32) / 2
    };
    let bottom = if panel == Panel::Vocabulary && cfg!(windows) {
        placed.y + placed.height as i32
    } else {
        (screen.bounds.bottom - (80.0 * scale).round() as i32).min(work.bottom)
    };
    Some(
        json!({"x":f64::from(left)/scale,"bottom":f64::from(bottom)/scale,
        "top":f64::from(work.top)/scale,"width":f64::from(placed.width)/scale,
        "height":f64::from(work.bottom-work.top)/scale}),
    )
}

pub fn show<R: Runtime>(app: &AppHandle<R>, panel: Panel, mut payload: Value) -> bool {
    let Some(host) = app.try_state::<PanelHost>() else {
        return false;
    };
    let core: CoreState<'_> = app.state();
    let prefs = core.get_preferences();
    let theme = json!(prefs.theme_mode)
        .as_str()
        .unwrap_or("system")
        .to_owned();
    if matches!(panel, Panel::Vocabulary | Panel::InsertFallback) {
        let mode = prefs
            .capsule_display_mode_v2
            .unwrap_or(prefs.capsule_display_mode);
        let layout = screen(app, mode)
            .and_then(|screen| card_layout(screen, panel, payload.as_array().map_or(1, Vec::len)));
        let mut cards = host.cards.lock();
        if panel == Panel::Vocabulary {
            if cards.fallback.is_some() {
                cards.deferred = true;
                return true;
            }
            // Only the Windows coordinator can validate the observing HWND, PID,
            // caret and source epoch. Fall through to its existing position_vocab_card.
            let observed = payload.as_array().and_then(|items| {
                let id = items.first()?["observationId"].as_u64()?;
                items
                    .iter()
                    .all(|item| item["observationId"] == id)
                    .then_some(id)
            });
            if cfg!(windows)
                && observed.is_some()
                && prefs.vocabulary_learning_settings.suggestion_position
                    == VocabularySuggestionPosition::NearInput
            {
                host.windows.hide(panel);
                cards.vocabulary = None;
                cards.anchored = true;
                return false;
            }
            if cards.anchored {
                if let Some(window) = app.get_webview_window("capsule") {
                    let _ = window.hide();
                }
                cards.anchored = false;
            }
            let ids = payload
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|row| row["id"].as_str().map(str::to_owned))
                .collect();
            let packet = json!({"items":payload,"cardLayout":layout});
            return match host.windows.show_scoped(panel, theme, packet) {
                Ok((_, generation)) => {
                    cards.vocabulary = Some(generation);
                    cards.suggestion_ids = ids;
                    true
                }
                Err(error) => {
                    cards.vocabulary = None;
                    log::warn!("Opening vocabulary card failed: {error}");
                    false
                }
            };
        }
        let (Some(id), Some(text)) = (payload["presentationId"].as_u64(), payload["text"].as_str())
        else {
            return false;
        };
        if cards.fallback.as_ref().is_some_and(|card| card.id > id) {
            return true;
        }
        let text = text.to_owned();
        payload["cardLayout"] = json!(layout);
        // The insertion result has priority, as in the shared React capsule.
        // Preserve Core's pending entries and their original absolute deadlines.
        if cards.vocabulary.take().is_some() {
            host.windows.hide(Panel::Vocabulary);
            cards.deferred = true;
        }
        if cards.anchored {
            if let Some(window) = app.get_webview_window("capsule") {
                let _ = window.hide();
            }
            cards.deferred = true;
        }
        return match host.windows.show_scoped(panel, theme, payload) {
            Ok((_, generation)) => {
                cards.fallback = Some(Fallback {
                    generation,
                    id,
                    text,
                });
                true
            }
            Err(error) => {
                cards.fallback = None;
                log::warn!("Opening insertion result failed: {error}");
                false
            }
        };
    }
    if matches!(panel, Panel::VoiceEdit | Panel::SelectionIntent) {
        let id = presented_session(app, panel);
        let mut sessions = host.sessions.lock();
        return match host.windows.show_scoped(panel, theme, payload) {
            Ok((_, generation)) => {
                sessions.remove(&panel);
                if let Some(id) = id {
                    sessions.insert(panel, (generation, id));
                }
                true
            }
            Err(error) => {
                log::warn!("Opening the native {panel:?} panel failed: {error}");
                false
            }
        };
    }
    match host.windows.show(panel, theme, payload) {
        Ok(_) => true,
        Err(error) => {
            log::warn!("Opening the native {panel:?} panel failed: {error}");
            false
        }
    }
}

pub fn hide<R: Runtime>(app: &AppHandle<R>, panel: Panel) -> bool {
    let Some(host) = app.try_state::<PanelHost>() else {
        return false;
    };
    match panel {
        Panel::InsertFallback => {
            let mut cards = host.cards.lock();
            let owned = cards.fallback.take().is_some();
            let hidden = host.windows.hide(panel);
            let resume = std::mem::take(&mut cards.deferred);
            drop(cards);
            if resume {
                let core: CoreState<'_> = app.state();
                let coord: CoordinatorOpsState<'_> = app.state();
                coord.refresh_vocab_suggestion_presentation(!core.pending_corrections().is_empty());
            }
            owned || hidden
        }
        Panel::Vocabulary => {
            let mut cards = host.cards.lock();
            cards.suggestion_ids.clear();
            let owned = cards.vocabulary.take().is_some() || cards.deferred;
            cards.deferred = false;
            let anchored = std::mem::take(&mut cards.anchored);
            (host.windows.hide(panel) || owned) && !anchored
        }
        Panel::VoiceEdit | Panel::SelectionIntent => {
            let mut sessions = host.sessions.lock();
            sessions.remove(&panel);
            host.windows.hide(panel)
        }
        _ => host.windows.hide(panel),
    }
}

pub fn event<R: Runtime>(app: &AppHandle<R>, panel: Panel, name: &str, payload: Value) -> bool {
    app.try_state::<PanelHost>()
        .is_some_and(|host| host.windows.event(panel, name, payload))
}

pub fn pid<R: Runtime>(app: &AppHandle<R>, panel: Panel) -> Option<u32> {
    app.try_state::<PanelHost>()?.windows.pid(panel)
}

pub(crate) fn update_interface<R: Runtime>(
    app: &AppHandle<R>,
    locale: Option<&str>,
    theme: Option<&str>,
) {
    if let Some(host) = app.try_state::<PanelHost>() {
        host.windows.update_interface(locale, theme);
    }
}

pub(super) fn stop(app: &AppHandle) {
    if let Some(host) = app.try_state::<PanelHost>() {
        host.windows.stop();
        *host.cards.lock() = Cards::default();
        host.sessions.lock().clear();
    }
}
