use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{json, Value};

use crate::{required_str, Host};

pub(crate) enum Picker<'a> {
    Directory { title: &'a str },
    OpenZip,
    Save { file_name: &'a str, filter: &'a str },
}

fn selection(status: i32, output: &[u8]) -> Result<Option<PathBuf>, String> {
    match status {
        0 => {
            let path =
                String::from_utf8(output.to_vec()).map_err(|_| "Invalid file picker response")?;
            let path = path.trim_end_matches(['\r', '\n']);
            if path.is_empty() {
                return Err("File picker returned an empty path".into());
            }
            let path = PathBuf::from(path);
            if !path.is_absolute() {
                return Err("File picker must return an absolute path".into());
            }
            Ok(Some(path))
        }
        1 => Ok(None),
        _ => Err(format!("File picker failed (exit {status})")),
    }
}

pub(crate) fn pick(picker: Picker<'_>) -> Result<Option<PathBuf>, String> {
    let portal_mode = match picker {
        Picker::Directory { title } => openless_linux_host::PortalPickerMode::Directory { title },
        Picker::OpenZip => openless_linux_host::PortalPickerMode::OpenFile {
            title: "OpenLess",
            filter_label: "Style Pack ZIP",
            glob: "*.zip",
        },
        Picker::Save { file_name, filter } => {
            let safe_name = file_name.replace(['/', '\\', '\n', '\r'], "_");
            let glob = if filter.contains("*.wav") {
                "*.wav"
            } else if filter.contains("*.zip") {
                "*.zip"
            } else {
                "*"
            };
            match openless_linux_host::pick_via_portal(
                openless_linux_host::PortalPickerMode::SaveFile {
                    title: "OpenLess",
                    current_name: &safe_name,
                    filter_label: filter,
                    glob,
                },
            ) {
                Ok(choice) => return Ok(choice),
                Err(openless_linux_host::PortalPickerError::Failed(error)) => return Err(error),
                Err(openless_linux_host::PortalPickerError::Unavailable(_)) => {
                    return pick_via_cli_dialog(picker);
                }
            }
        }
    };
    match openless_linux_host::pick_via_portal(portal_mode) {
        Ok(choice) => Ok(choice),
        Err(openless_linux_host::PortalPickerError::Failed(error)) => Err(error),
        Err(openless_linux_host::PortalPickerError::Unavailable(_)) => pick_via_cli_dialog(picker),
    }
}

fn dialog_title(title: &str) -> String {
    let sanitized = title.trim().trim_start_matches('-');
    if sanitized.is_empty() || sanitized.chars().any(char::is_control) {
        "OpenLess".into()
    } else {
        sanitized.to_owned()
    }
}

/// Pure CLI fallback argument plans (`program`, `args`) — built without
/// spawning anything so tests can assert bounded, shell-free arguments.
fn cli_dialog_plans(picker: Picker<'_>) -> Vec<(&'static str, Vec<String>)> {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
    let (kde, gnome): (Vec<String>, Vec<String>) = match picker {
        Picker::Directory { title } => {
            let title = dialog_title(title);
            (
                vec![
                    "--title".into(),
                    title.clone(),
                    "--getexistingdirectory".into(),
                    home.clone(),
                ],
                vec![
                    "--file-selection".into(),
                    "--directory".into(),
                    format!("--title={title}"),
                    format!("--filename={home}/"),
                ],
            )
        }
        Picker::OpenZip => (
            vec![
                "--getopenfilename".into(),
                home.clone(),
                "Style Pack ZIP (*.zip)".into(),
            ],
            vec![
                "--file-selection".into(),
                "--file-filter=Style Pack ZIP | *.zip".into(),
                format!("--filename={home}/"),
            ],
        ),
        Picker::Save { file_name, filter } => {
            let safe_name = file_name.replace(['/', '\\', '\n', '\r'], "_");
            let path = format!("{home}/{safe_name}");
            (
                vec!["--getsavefilename".into(), path.clone(), filter.into()],
                vec![
                    "--file-selection".into(),
                    "--save".into(),
                    "--confirm-overwrite".into(),
                    format!("--filename={path}"),
                ],
            )
        }
    };
    vec![("kdialog", kde), ("zenity", gnome)]
}

fn pick_via_cli_dialog(picker: Picker<'_>) -> Result<Option<PathBuf>, String> {
    for (program, args) in cli_dialog_plans(picker) {
        let mut child = match Command::new(program)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("Cannot open file picker: {error}")),
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(300);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let mut stdout = Vec::new();
                    if let Some(mut pipe) = child.stdout.take() {
                        use std::io::Read;
                        let _ = pipe.read_to_end(&mut stdout);
                    }
                    return selection(status.code().unwrap_or(-1), &stdout);
                }
                Ok(None) if std::time::Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("File picker timed out and was closed".into());
                }
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(200)),
                Err(error) => return Err(format!("Cannot open file picker: {error}")),
            }
        }
    }
    Err("No native file picker is installed (install kdialog or zenity)".into())
}

pub fn app_icons(names: impl IntoIterator<Item = String>) -> BTreeMap<String, String> {
    let requested: Vec<_> = names.into_iter().take(64).collect();
    if requested.is_empty() {
        return BTreeMap::new();
    }
    let mut dirs = Vec::new();
    if let Some(home) = std::env::var_os("XDG_DATA_HOME") {
        dirs.push(PathBuf::from(home));
    } else if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".local/share"));
    }
    dirs.extend(
        std::env::var_os("XDG_DATA_DIRS")
            .map(|value| std::env::split_paths(&value).collect::<Vec<_>>())
            .unwrap_or_else(|| vec!["/usr/local/share".into(), "/usr/share".into()]),
    );
    let mut result = BTreeMap::new();
    for directory in &dirs {
        let Ok(entries) = std::fs::read_dir(directory.join("applications")) else {
            continue;
        };
        for entry in entries.flatten().take(4096) {
            let path = entry.path();
            if path.extension().and_then(|x| x.to_str()) != Some("desktop") {
                continue;
            }
            if std::fs::metadata(&path).is_ok_and(|m| m.len() > 128 * 1024) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let mut section = false;
            let (mut name, mut icon, mut class) = ("", "", "");
            for line in text.lines() {
                if line.starts_with('[') {
                    section = line == "[Desktop Entry]";
                }
                if !section {
                    continue;
                }
                if let Some(value) = line.strip_prefix("Name=") {
                    name = value;
                }
                if let Some(value) = line.strip_prefix("Icon=") {
                    icon = value;
                }
                if let Some(value) = line.strip_prefix("StartupWMClass=") {
                    class = value;
                }
            }
            let stem = path
                .file_stem()
                .and_then(|x| x.to_str())
                .unwrap_or_default();
            let matching: Vec<_> = requested
                .iter()
                .filter(|key| {
                    let id = key
                        .strip_prefix("linux:")
                        .unwrap_or(key)
                        .trim_end_matches(".desktop");
                    [name, class, stem].iter().any(|candidate| {
                        !candidate.is_empty() && candidate.eq_ignore_ascii_case(id)
                    })
                })
                .collect();
            if matching.is_empty() || icon.is_empty() {
                continue;
            }
            let mut paths = Vec::new();
            if Path::new(icon).is_absolute() {
                paths.push(PathBuf::from(icon));
            } else if !icon.contains(['/', '\\']) && !icon.starts_with('.') {
                for dir in &dirs {
                    for size in ["64x64", "48x48", "128x128", "32x32"] {
                        paths.push(dir.join(format!(
                            "icons/hicolor/{size}/apps/{}.png",
                            icon.trim_end_matches(".png")
                        )));
                    }
                    paths.push(dir.join(format!("pixmaps/{}.png", icon.trim_end_matches(".png"))));
                }
            }
            for file in paths {
                if !std::fs::metadata(&file).is_ok_and(|m| m.is_file() && m.len() <= 1024 * 1024) {
                    continue;
                }
                let Ok(bytes) = std::fs::read(file) else {
                    continue;
                };
                if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                    continue;
                }
                let data = format!("data:image/png;base64,{}", crate::base64_encode(&bytes));
                for key in &matching {
                    result.entry((*key).clone()).or_insert_with(|| data.clone());
                }
                break;
            }
        }
    }
    result
}

pub(crate) fn dispatch(host: &Host, command: &str, args: &Value) -> Option<Result<Value, String>> {
    let known = matches!(
        command,
        "get_app_style_routing"
            | "refresh_app_style_catalog"
            | "set_app_style_assignment"
            | "clear_input_app_history"
            | "get_input_app_icons"
            | "get_activity_app_icons"
            | "pick_directory"
            | "open_external_url"
            | "export_audio_recording"
            | "trigger_microphone_prompt"
    );
    if !known {
        return None;
    }
    Some((|| {
        match command {
            "pick_directory" => {
                return Ok(json!(pick(Picker::Directory {
                    title: args
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("OpenLess"),
                })?))
            }
            "open_external_url" => {
                openless_linux_host::open_external(required_str(args, "url")?)
                    .map_err(|e| e.to_string())?;
                return Ok(Value::Null);
            }
            _ => {}
        }
        let backend = host.backend.as_deref().ok_or("Backend unavailable")?;
        match command {
            "get_app_style_routing" => Ok(crate::json_value(
                backend.app_style_routing().map_err(|e| e.to_string())?,
            )),
            "refresh_app_style_catalog" => {
                let runtime = host.runtime.as_ref().ok_or("Runtime unavailable")?;
                Ok(crate::json_value(
                    runtime
                        .block_on(backend.refresh_app_style_catalog())
                        .map_err(|e| e.to_string())?,
                ))
            }
            "set_app_style_assignment" => {
                let assignment = serde_json::from_value(
                    args.get("assignment")
                        .cloned()
                        .ok_or("Missing assignment")?,
                )
                .map_err(|e| e.to_string())?;
                Ok(crate::json_value(
                    backend
                        .set_app_style_assignment(assignment)
                        .map_err(|e| e.to_string())?,
                ))
            }
            "clear_input_app_history" => Ok(crate::json_value(
                backend
                    .clear_input_app_history()
                    .map_err(|e| e.to_string())?,
            )),
            "get_input_app_icons" => Ok(json!(app_icons(
                backend
                    .app_style_routing()
                    .map_err(|e| e.to_string())?
                    .apps
                    .into_iter()
                    .map(|entry| entry.app.id)
            ))),
            "get_activity_app_icons" => {
                let year = args
                    .get("year")
                    .and_then(Value::as_u64)
                    .and_then(|v| u32::try_from(v).ok())
                    .ok_or("Invalid year")?;
                Ok(json!(app_icons(
                    backend
                        .list_activity_apps(year)
                        .map_err(|e| e.to_string())?
                        .into_iter()
                        .take(5)
                        .map(|(name, _)| name)
                )))
            }
            "trigger_microphone_prompt" => {
                let runtime = host.runtime.as_ref().ok_or("Runtime unavailable")?;
                runtime
                    .block_on(backend.services().platform.request_microphone_permission())
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            "export_audio_recording" => {
                let id = required_str(args, "sessionId")?;
                let file_name = openless_core::recording_retention::recording_export_file_name(id)
                    .ok_or("Invalid recording session ID")?;
                let entry = backend
                    .read_history_entry(id)
                    .map_err(|e| e.to_string())?
                    .ok_or("History entry not found")?;
                let configured = backend.get_preferences().quick_note_export_directory;
                let destination = if entry.source == openless_core::HistorySource::QuickNote
                    && !configured.trim().is_empty()
                {
                    let directory = PathBuf::from(configured.trim());
                    if !directory.is_absolute() {
                        return Err("Export directory must be absolute".into());
                    }
                    directory.join(file_name)
                } else {
                    pick(Picker::Save {
                        file_name: &file_name,
                        filter: "WAV audio (*.wav)",
                    })?
                    .ok_or("user cancelled")?
                };
                openless_core::recording_retention::export_recording(backend.data_dir(), id, &destination)
                    .map_err(|e| e.to_string())?;
                Ok(json!(destination))
            }
            _ => unreachable!("known command must have an implementation"),
        }
    })())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_commands_use_real_core_state_and_validate_system_inputs() {
        openless_linux_host::install_host_ports().unwrap();
        use std::sync::{Arc, Mutex};
        let directory =
            std::env::temp_dir().join(format!("openless-system-api-{}", uuid::Uuid::new_v4()));
        let backend = Arc::new(
            openless_core::OpenLessBackend::new(
                openless_core::BackendConfig {
                    data_dir: directory.clone(),
                    ..openless_core::BackendConfig::for_profile(
                        openless_linux_host::default_linux_platform_profile(),
                    )
                },
                openless_core::BackendDependencies::unsupported(),
            )
            .unwrap(),
        );
        let (events, _) = tokio::sync::mpsc::channel(16);
        let host = Host {
            headless: true,
            shutdown: Default::default(),
            backend: Some(backend),
            ask: None,
            runtime: Some(Arc::new(tokio::runtime::Runtime::new().unwrap())),
            settings_runtime: None,
            shortcut_recording_active: Default::default(),
            host_events: events,
            selection_preview_pending: Default::default(),
            voice_edit: Arc::new(crate::voice_edit::VoiceEdit::default()),
            text_access: Default::default(),
            global_shortcuts: Default::default(),
            tray_active: Default::default(),
            discovery: Default::default(),
            mic_monitor: Arc::new(Mutex::new(None)),
        };
        let config = crate::ctl::handle_request(&host, &json!({"cmd": "config_get"}));
        assert_eq!(config["ok"], true);
        assert!(config["result"]["preferences"].is_object());
        assert!(config["result"]["revision"].is_number());
        let called = crate::ctl::handle_request(
            &host,
            &json!({"cmd": "config_call", "command": "get_settings_snapshot", "arguments": {}}),
        );
        assert_eq!(called["result"], config["result"]);
        assert_eq!(
            crate::ctl::handle_request(&host, &json!({"cmd": "config_set", "edits": []}))["ok"],
            false
        );
        assert_eq!(
            crate::ctl::handle_request(
                &host,
                &json!({"cmd": "config_call", "command": "get_settings", "arguments": []})
            )["ok"],
            false
        );
        let state = dispatch(&host, "get_app_style_routing", &json!({}))
            .unwrap()
            .unwrap();
        assert!(state["apps"].is_array());
        assert!(dispatch(&host, "set_app_style_assignment", &json!({}))
            .unwrap()
            .is_err());
        assert!(dispatch(&host, "clear_input_app_history", &json!({}))
            .unwrap()
            .unwrap()["apps"]
            .is_array());
        assert_eq!(
            dispatch(&host, "get_input_app_icons", &json!({}))
                .unwrap()
                .unwrap(),
            json!({})
        );
        assert!(dispatch(
            &host,
            "export_audio_recording",
            &json!({"sessionId":"../../secret"})
        )
        .unwrap()
        .is_err());
        assert!(dispatch(
            &host,
            "open_external_url",
            &json!({"url":"file:///etc/passwd"})
        )
        .unwrap()
        .is_err());
        assert!(dispatch(&host, "unrecognized_command", &json!({})).is_none());
        assert!(host.shutdown.request());
        assert!(crate::dispatch(&host, "get_settings", &json!({})).is_err());
        assert_eq!(
            crate::ctl::handle_request(&host, &json!({"cmd":"config_get"}))["ok"],
            false
        );
        drop(host);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn picker_cancel_is_not_confused_with_missing_or_failed_tool() {
        assert!(selection(1, b"").unwrap().is_none());
        assert!(selection(2, b"").is_err());
        assert!(selection(0, b"").is_err());
        assert!(selection(0, b"relative.zip\n").is_err());
        assert_eq!(
            selection(0, b"/tmp/selected file.zip\n").unwrap().unwrap(),
            Path::new("/tmp/selected file.zip")
        );
    }

    #[test]
    fn cli_dialog_plans_stay_bounded_and_titles_can_never_masquerade_as_options() {
        let directory = cli_dialog_plans(Picker::Directory {
            title: "--getexistingdirectory",
        });
        assert_eq!(directory.len(), 2);
        assert_eq!(directory[0].0, "kdialog");
        assert_eq!(directory[1].0, "zenity");
        assert_eq!(directory[0].1[0], "--title");
        assert_eq!(directory[0].1[1], "getexistingdirectory");
        assert!(!directory[0].1[1].starts_with('-'));
        assert_eq!(directory[1].1[2], "--title=getexistingdirectory");
        let zip = cli_dialog_plans(Picker::OpenZip);
        assert_eq!(zip[0].1[0], "--getopenfilename");
        assert!(zip[1]
            .1
            .iter()
            .any(|arg| arg == "--file-filter=Style Pack ZIP | *.zip"));
        let save = cli_dialog_plans(Picker::Save {
            file_name: "evil/..\\name.zip",
            filter: "WAV audio (*.wav)",
        });
        assert!(save[0]
            .1
            .iter()
            .any(|arg| arg.ends_with("/evil_.._name.zip")));
        assert!(save[1]
            .1
            .iter()
            .any(|arg| arg == "--confirm-overwrite"));
        for (_, args) in directory.iter().chain(zip.iter()).chain(save.iter()) {
            assert!(args.iter().all(|arg| !arg.contains('\n') && !arg.contains('\r')));
        }
        assert_eq!(dialog_title(""), "OpenLess");
        assert_eq!(dialog_title("-"), "OpenLess");
        assert_eq!(dialog_title("line\nbreak"), "OpenLess");
        assert_eq!(dialog_title("--folder picker"), "folder picker");
        assert_eq!(dialog_title("选择文件夹"), "选择文件夹");
    }
}
