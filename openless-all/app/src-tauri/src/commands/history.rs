use super::*;
use tauri_plugin_dialog::{DialogExt, FilePath};

#[tauri::command]
pub fn list_history(core: CoreState<'_>) -> Result<Vec<DictationSession>, String> {
    core.list_history().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn delete_history_entry(core: CoreState<'_>, id: String) -> Result<(), String> {
    if !is_valid_session_id(&id) {
        return Err("invalid session id".into());
    }
    if core
        .snapshot()
        .dictation
        .session_id
        .is_some_and(|active| active.to_string() == id)
    {
        return Err("cannot delete the active recording; stop or cancel it first".into());
    }
    core.delete_history(&id).map_err(|e| e.to_string())?;
    remove_recording_files(&id);
    Ok(())
}

#[tauri::command]
pub fn clear_history(core: CoreState<'_>) -> Result<(), String> {
    if core.snapshot().dictation.session_id.is_some() {
        return Err("cannot clear history while a recording is active".into());
    }
    let entries = core.list_history().map_err(|e| e.to_string())?;
    core.clear_history().map_err(|e| e.to_string())?;
    for entry in entries {
        if entry.source != openless_core::HistorySource::QuickNote {
            remove_recording_files(&entry.id);
        }
    }
    Ok(())
}

/// Returns daily activity summaries ascending by date, independent of history retention.
#[tauri::command]
pub fn get_activity_stats(core: CoreState<'_>) -> Vec<ActivityDay> {
    core.list_activity()
        .expect("activity snapshot should only fail after a poisoned lock")
}

#[tauri::command]
pub fn get_activity_apps(core: CoreState<'_>, year: u32) -> Result<Vec<(String, u32)>, String> {
    core.list_activity_apps(year)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_activity_app_icons(
    app: tauri::AppHandle,
    core: CoreState<'_>,
    year: u32,
) -> Result<std::collections::BTreeMap<String, String>, String> {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    let names: Vec<_> = core
        .list_activity_apps(year)
        .map_err(|error| error.to_string())?
        .into_iter()
        .take(5)
        .map(|(name, _)| name)
        .collect();
    #[cfg(target_os = "macos")]
    {
        let recorded_apps = core
            .list_history()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|record| Some((record.app_name?, record.app_bundle_id?)));
        Ok(crate::activity_app_icons::macos_icons(&app, names, recorded_apps).await)
    }
    #[cfg(target_os = "windows")]
    {
        let _ = app;
        Ok(crate::activity_app_icons::windows_icons(names).await)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (app, core, year);
        Ok(std::collections::BTreeMap::new())
    }
}

fn recording_path_candidates(session_id: &str) -> Result<[std::path::PathBuf; 2], String> {
    if !is_valid_session_id(session_id) {
        return Err("invalid session id".into());
    }
    Ok([
        crate::persistence::recording_path_for_session(session_id).map_err(|e| e.to_string())?,
        crate::persistence::quick_note_recording_path_for_session(session_id)
            .map_err(|e| e.to_string())?,
    ])
}

fn existing_recording_path(session_id: &str) -> Result<std::path::PathBuf, String> {
    let candidates = recording_path_candidates(session_id)?;
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| "recording not found".to_string())
}

fn remove_recording_files(session_id: &str) {
    if let Ok(candidates) = recording_path_candidates(session_id) {
        for path in candidates {
            let raw_path = path.with_extension("raw.wav");
            let _ = std::fs::remove_file(path);
            let _ = std::fs::remove_file(raw_path);
        }
    }
}

/// Reads an archived history reference image as a base64 data URL, or `None` if absent.
#[tauri::command]
pub async fn read_history_reference_image(
    core: CoreState<'_>,
    session_id: String,
    file_name: String,
) -> Result<Option<String>, String> {
    if !is_valid_session_id(&session_id) {
        return Err("invalid session id".into());
    }
    let Some(mime) = openless_core::history::history_material_mime(&file_name) else {
        return Err("invalid history image filename".into());
    };
    let Some(path) =
        openless_core::history::history_material_file_path(core.data_dir(), &session_id, &file_name)
    else {
        return Err("invalid history image path".into());
    };
    let meta = match tokio::fs::symlink_metadata(&path).await {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("read image metadata failed: {err}")),
    };
    if !meta.is_file()
        || meta.file_type().is_symlink()
        || meta.len() > openless_core::dictation_references::MAX_BYTES
    {
        return Ok(None);
    }
    let data = match tokio::fs::read(&path).await {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("read image failed: {err}")),
    };
    if data.is_empty() {
        return Ok(None);
    }
    let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &data);
    Ok(Some(format!("data:{mime};base64,{b64}")))
}

#[tauri::command]
pub fn delete_history_reference_image(
    core: CoreState<'_>,
    session_id: String,
    sequence: u32,
) -> Result<Option<DictationSession>, String> {
    if !is_valid_session_id(&session_id) {
        return Err("invalid session id".into());
    }
    core.delete_history_reference_image(&session_id, sequence)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn read_audio_recording(session_id: String) -> Result<String, String> {
    if !is_valid_session_id(&session_id) {
        return Err("invalid session id".into());
    }
    let path = existing_recording_path(&session_id)?;
    let _lease = crate::persistence::acquire_recording_archive_lease(&path);
    let data = tokio::fs::read(&path).await.map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "recording not found".into()
        } else {
            format!("read wav failed: {e}")
        }
    })?;
    log::info!(
        "[history] read_audio_recording id={session_id} bytes={} head={:?}",
        data.len(),
        &data.get(..16)
    );
    let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &data);
    let data_url = format!("data:audio/wav;base64,{b64}");
    log::info!(
        "[history] read_audio_recording data_url_len={}",
        data_url.len()
    );
    Ok(data_url)
}

/// Exports an archived recording WAV to a user-selected path via native save dialog.
#[tauri::command]
pub async fn export_audio_recording(
    app: tauri::AppHandle,
    core: CoreState<'_>,
    session_id: String,
) -> Result<String, String> {
    if !is_valid_session_id(&session_id) {
        return Err("invalid session id".into());
    }

    let is_quick_note = core
        .list_history()
        .map(|entries| {
            entries.into_iter().any(|entry| {
                entry.id == session_id && entry.source == openless_core::HistorySource::QuickNote
            })
        })
        .unwrap_or(false);
    let configured_directory = if is_quick_note {
        core.get_preferences()
            .quick_note_export_directory
            .trim()
            .to_string()
    } else {
        String::new()
    };

    tokio::task::spawn_blocking(move || -> Result<String, String> {
        let src = existing_recording_path(&session_id)?;
        let _lease = crate::persistence::acquire_recording_archive_lease(&src);

        if configured_directory.is_empty() {
            let file_path = app
                .dialog()
                .file()
                .add_filter("WAV audio", &["wav"])
                .set_file_name(format!("openless-recording-{session_id}.wav"))
                .blocking_save_file();

            let Some(file_path) = file_path else {
                return Err("user cancelled".into());
            };

            return export_recording_to_destination(&app, file_path, &src);
        }

        let directory = std::path::PathBuf::from(configured_directory);
        std::fs::create_dir_all(&directory).map_err(export_recording_failed)?;
        let destination = directory.join(format!("openless-recording-{session_id}.wav"));
        copy_recording_to_path(&src, &destination)?;
        Ok(destination.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| format!("internal error: {e}"))?
}

fn export_recording_to_destination(
    app: &tauri::AppHandle,
    file_path: FilePath,
    source: &std::path::Path,
) -> Result<String, String> {
    #[cfg(target_os = "android")]
    if let FilePath::Url(url) = &file_path {
        if url.scheme() == "content" {
            copy_recording_to_mobile_url(app, &file_path, source)?;
            return Ok(url.to_string());
        }
    }

    #[cfg(target_os = "ios")]
    if let FilePath::Url(url) = &file_path {
        if url.scheme() == "file" {
            copy_recording_to_mobile_url(app, &file_path, source)?;
            return Ok(url.to_string());
        }
    }

    let destination = file_path.into_path().map_err(export_recording_failed)?;
    copy_recording_to_path(source, &destination)?;
    Ok(destination.to_string_lossy().into_owned())
}

const RECORDING_EXPORT_FAILED: &str = "recording export failed";

fn open_recording_source(source: &std::path::Path) -> Result<std::fs::File, String> {
    std::fs::File::open(source).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            "recording not found".to_string()
        } else {
            export_recording_failed(error)
        }
    })
}

fn export_recording_failed(error: impl std::fmt::Display) -> String {
    log::error!("[history] audio recording export failed: {error}");
    RECORDING_EXPORT_FAILED.to_string()
}

fn copy_recording_to_path(
    source: &std::path::Path,
    destination: &std::path::Path,
) -> Result<(), String> {
    let mut source_file = open_recording_source(source)?;
    let mut destination_file =
        std::fs::File::create(destination).map_err(export_recording_failed)?;
    std::io::copy(&mut source_file, &mut destination_file)
        .map(|_| ())
        .map_err(export_recording_failed)
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn copy_recording_to_mobile_url(
    app: &tauri::AppHandle,
    destination: &FilePath,
    source: &std::path::Path,
) -> Result<(), String> {
    use tauri_plugin_fs::{FsExt, OpenOptions};

    let mut source_file = open_recording_source(source)?;
    let mut options = OpenOptions::new();
    options.write(true).truncate(true).create(true);
    let mut destination_file = match app.fs().open(destination.clone(), options) {
        Ok(file) => file,
        Err(error) => {
            #[cfg(target_os = "ios")]
            let _ = app
                .fs()
                .stop_accessing_security_scoped_resource(destination.clone());
            return Err(export_recording_failed(error));
        }
    };

    let copy_result = std::io::copy(&mut source_file, &mut destination_file)
        .map(|_| ())
        .map_err(export_recording_failed);

    #[cfg(target_os = "ios")]
    let stop_result = app
        .fs()
        .stop_accessing_security_scoped_resource(destination.clone())
        .map_err(export_recording_failed);

    if let Err(error) = copy_result {
        #[cfg(target_os = "ios")]
        let _ = stop_result;
        return Err(error);
    }

    #[cfg(target_os = "ios")]
    stop_result?;
    Ok(())
}

#[path = "history_retranscription.rs"]
mod retranscription;
pub use retranscription::HistoryRetranscriptionResult;

/// Re-transcribes an archived history recording using the current ASR provider (no polish).
#[tauri::command]
pub async fn retranscribe_recording(
    core: CoreState<'_>,
    session_id: String,
) -> Result<HistoryRetranscriptionResult, String> {
    if !is_valid_session_id(&session_id) {
        return Err("historyRetranscribeInvalidId".into());
    }
    let path = existing_recording_path(&session_id)?;
    let _lease = crate::persistence::acquire_recording_archive_lease(&path);
    retranscription::retranscribe_recording_with_path(&core, session_id, |_| Ok(path)).await
}

#[tauri::command]
pub fn apply_quick_note_repolish(
    core: CoreState<'_>,
    session_id: String,
    text: String,
    style_pack_id: Option<String>,
) -> Result<DictationSession, String> {
    if !is_valid_session_id(&session_id) {
        return Err("invalid session id".into());
    }
    core.apply_history_repolish(&session_id, text, style_pack_id)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod retranscription_path_tests {
    #[test]
    fn recording_paths_reject_non_session_ids() {
        assert!(super::recording_path_candidates("../../victim").is_err());
        assert!(super::recording_path_candidates("not-a-session").is_err());
    }
}

fn require_learning_window(window: &Window) -> Result<(), String> {
    if window.label() == "main" { Ok(()) } else { Err("learningWindowDenied".into()) }
}

#[tauri::command]
pub fn begin_history_learning(window: Window, core: CoreState<'_>, history_id: String)
    -> Result<openless_core::api::history_learning::LearningSource, String> {
    require_learning_window(&window)?;
    core.begin_history_learning(&history_id).map_err(|e| e.message)
}

#[tauri::command]
pub fn submit_history_learning(window: Window, core: CoreState<'_>, token: String,
    corrected_text: String, request_vocabulary: bool, request_expression: bool)
    -> Result<openless_core::api::history_learning::LearningResult, String> {
    require_learning_window(&window)?;
    core.submit_history_learning(&token, corrected_text, request_vocabulary, request_expression).map_err(|e| e.message)
}

#[tauri::command]
pub fn accept_history_learning(window: Window, core: CoreState<'_>, token: String, candidate_id: String)
    -> Result<bool, String> {
    require_learning_window(&window)?;
    core.accept_history_learning(&token, &candidate_id).map_err(|e| e.message)
}

#[tauri::command]
pub fn cancel_history_learning(window: Window, core: CoreState<'_>, token: String) -> Result<(), String> {
    require_learning_window(&window)?;
    core.cancel_history_learning(&token);
    Ok(())
}
