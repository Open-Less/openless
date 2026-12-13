//! Main-window updater. Only the host holds the signed Update and installer bytes.
use super::PlatformCommand;
use crate::commands::{self, CoreState};
use openless_core::shared_types::UpdateChannel;
use openless_tauri_shared::update_source::{self, ReleaseSource};
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};
use uuid::Uuid;

const RELEASES: &str = "https://github.com/Open-Less/openless/releases";
const CHECK_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Default, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Status {
    #[default]
    Idle,
    Checking,
    None,
    Error,
    Available,
    Downloading,
    Installing,
    Downloaded,
    InstallError,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    operation_id: String,
    status: Status,
    automatic: bool,
    channel: UpdateChannel,
    current_version: String,
    version: Option<String>,
    downloaded: u64,
    content_length: Option<u64>,
    error_message: Option<String>,
    action_error: Option<String>,
}

#[derive(Default)]
struct Operation {
    snapshot: Snapshot,
    candidate: Option<Update>,
    last_check: Option<(UpdateChannel, Instant)>,
    acting: bool,
}

#[derive(Default)]
struct Controller(Arc<Mutex<Operation>>);

pub(super) fn handles(command: &str) -> bool {
    matches!(
        command,
        "desktop_check_update" | "desktop_update_status" | "desktop_update_action"
    )
}

/// Route only from the native main window. The platform callback must map
/// restart_app to its existing cleanup and main-thread restart handler.
pub(super) async fn dispatch(
    app: &AppHandle,
    command: &str,
    args: &Value,
    platform: PlatformCommand,
) -> Result<Value, String> {
    if !cfg!(any(target_os = "macos", windows)) || !handles(command) {
        return Err("Unsupported desktop update request".into());
    }
    if app.try_state::<Controller>().is_none() {
        app.manage(Controller::default());
    }
    let controller = app.state::<Controller>();
    let operation = &controller.inner().0;
    if command == "desktop_update_status" {
        return Ok(json!(operation.lock().snapshot));
    }
    if !commands::get_platform_capabilities(app.state())
        .await?
        .supports_auto_update
    {
        if command == "desktop_check_update" && args["automatic"] == true {
            return Ok(Value::Null);
        }
        return Err("settings.about.updateError".into());
    }
    if command == "desktop_check_update" {
        return check(app, operation, args).await;
    }
    let id = args["operationId"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or("Missing update operation")?;
    let action = args["action"].as_str().ok_or("Missing update action")?;
    if action == "install" {
        let candidate = {
            let mut state = operation.lock();
            if state.snapshot.operation_id != id
                || state.snapshot.status != Status::Available
                || state.acting
            {
                return Err("settings.about.updateError".into());
            }
            let update = state.candidate.take().ok_or("settings.about.updateError")?;
            state.snapshot.status = Status::Downloading;
            update
        };
        let result = install(app, operation, candidate).await;
        let mut state = operation.lock();
        match result {
            Ok(()) => state.snapshot.status = Status::Downloaded,
            Err(error) => {
                state.snapshot.status = Status::InstallError;
                state.snapshot.error_message = Some(error);
            }
        }
        return Ok(json!(state.snapshot));
    }
    {
        let mut state = operation.lock();
        if state.snapshot.operation_id != id || state.acting {
            return Ok(json!(state.snapshot));
        }
        match (action, state.snapshot.status) {
            (
                "dismiss",
                Status::Available
                | Status::Downloaded
                | Status::InstallError
                | Status::None
                | Status::Error,
            ) => {
                state.candidate = None;
                state.snapshot = Snapshot::default();
                return Ok(Value::Null);
            }
            ("restart", Status::Downloaded) | ("manual", Status::InstallError) => {
                state.acting = true;
                state.snapshot.action_error = None;
            }
            _ => return Err("Invalid update action".into()),
        }
    }
    let result = if action == "restart" {
        platform(app, "restart_app", &Value::Null).map(|_| ())
    } else {
        commands::open_external_url(RELEASES.to_owned())
    };
    let mut state = operation.lock();
    state.acting = action == "restart" && result.is_ok();
    state.snapshot.action_error = result.err();
    Ok(json!(state.snapshot))
}

async fn check(
    app: &AppHandle,
    operation: &Mutex<Operation>,
    args: &Value,
) -> Result<Value, String> {
    let automatic = args["automatic"] == true;
    let core: CoreState<'_> = app.state();
    let channel = if automatic {
        if !core.get_preferences().auto_update_check {
            return Ok(Value::Null);
        }
        commands::get_update_channel(core)
    } else {
        super::argument::<UpdateChannel>(args, "channel")?
    };
    {
        let mut state = operation.lock();
        if !matches!(
            state.snapshot.status,
            Status::Idle | Status::None | Status::Error
        ) || (automatic
            && state.last_check.is_some_and(|(previous, time)| {
                previous == channel && time.elapsed() < Duration::from_secs(3600)
            }))
        {
            return Ok(json!(state.snapshot));
        }
        state.last_check = Some((channel, Instant::now()));
        state.snapshot = Snapshot {
            operation_id: Uuid::new_v4().to_string(),
            status: Status::Checking,
            automatic,
            channel,
            ..Default::default()
        };
    }
    let candidate = resolve(app, channel).await;
    let mut state = operation.lock();
    if automatic {
        let core: CoreState<'_> = app.state();
        if !core.get_preferences().auto_update_check
            || commands::get_update_channel(core) != channel
        {
            state.snapshot = Snapshot::default();
            return Ok(Value::Null);
        }
    }
    match candidate {
        Ok(Some(update)) => {
            state.snapshot.current_version = update.current_version.clone();
            state.snapshot.version = Some(update.version.clone());
            state.snapshot.status = Status::Available;
            state.candidate = Some(update);
        }
        Ok(None) => state.snapshot.status = Status::None,
        Err(error) => {
            state.snapshot.status = Status::Error;
            state.snapshot.error_message = Some(error);
        }
    }
    Ok(json!(state.snapshot))
}

// app_check_update_with_channel stores its result in a WebView resource table.
// A native main window uses the same updater and source policy with an app-owned Update.
async fn resolve(app: &AppHandle, channel: UpdateChannel) -> Result<Option<Update>, String> {
    let endpoint =
        url::Url::parse(&update_source::endpoint_template(channel)).map_err(|e| e.to_string())?;
    let updater = app
        .updater_builder()
        .timeout(CHECK_TIMEOUT)
        .endpoints(vec![endpoint])
        .map_err(|e| e.to_string())?
        .build()
        .map_err(|e| e.to_string())?;
    let (mirror, github) = tokio::join!(updater.check(), async {
        let manifest = tokio::time::timeout(CHECK_TIMEOUT, update_source::github_manifest(channel))
            .await
            .map_err(|_| "GitHub update check timed out")??;
        updater.restore_update(manifest).map_err(|e| e.to_string())
    });
    let mut update = match (mirror, github) {
        (Ok(Some(left)), Ok(Some(right))) => {
            let a = semver::Version::parse(&left.version).map_err(|e| e.to_string())?;
            let b = semver::Version::parse(&right.version).map_err(|e| e.to_string())?;
            let (first, second) = if a.cmp_precedence(&b).is_eq() {
                tokio::join!(
                    update_source::probe_download(&left.download_url),
                    update_source::probe_download(&right.download_url)
                )
            } else {
                (None, None)
            };
            match update_source::choose_release(&left.version, &right.version, first, second)? {
                ReleaseSource::Mirror => left,
                ReleaseSource::Github => right,
            }
        }
        (Ok(Some(candidate)), _) | (_, Ok(Some(candidate))) => candidate,
        (Err(primary), Err(secondary)) => {
            return Err(format!(
                "Official update source: {primary}; GitHub: {secondary}"
            ))
        }
        _ => return Ok(None),
    };
    let url = update_source::resolve_artifact_download_url(update.download_url.as_str()).await;
    set_download_url(&mut update, url)?;
    Ok(Some(update))
}

fn set_download_url(update: &mut Update, url: String) -> Result<(), String> {
    update.download_url = url::Url::parse(&url).map_err(|e| e.to_string())?;
    update.raw_json["url"] = Value::String(url);
    update.timeout = Some(Duration::from_secs(
        if update.download_url.host_str() == Some("dl.aeoform.com") {
            120
        } else {
            600
        },
    ));
    Ok(())
}

async fn download(update: &Update, operation: &Arc<Mutex<Operation>>) -> Result<Vec<u8>, String> {
    {
        let mut state = operation.lock();
        state.snapshot.downloaded = 0;
        state.snapshot.content_length = None;
    }
    // The updater verifies the signature before returning bytes. Never install a
    // partial response, or invoke a second installer after an installation error.
    let operation = Arc::clone(operation);
    update
        .download(
            move |length, total| {
                let mut state = operation.lock();
                state.snapshot.downloaded = state.snapshot.downloaded.saturating_add(length as u64);
                if let Some(size) = total {
                    state.snapshot.content_length = Some(size as u64);
                }
            },
            || {},
        )
        .await
        .map_err(|error| error.to_string())
}

async fn install(
    app: &AppHandle,
    operation: &Arc<Mutex<Operation>>,
    mut update: Update,
) -> Result<(), String> {
    if update.current_version.contains('-') && !update.version.contains('-') {
        commands::set_update_channel(app.state(), UpdateChannel::Stable)?;
    }
    let bytes = match download(&update, operation).await {
        Ok(bytes) => bytes,
        Err(error) => {
            let fallback =
                update_source::github_fallback_for_cdn_artifact(update.download_url.as_str())
                    .ok_or(error)?;
            set_download_url(&mut update, fallback)?;
            download(&update, operation).await?
        }
    };
    operation.lock().snapshot.status = Status::Installing;
    tauri::async_runtime::spawn_blocking(move || {
        update.install(bytes).map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}
