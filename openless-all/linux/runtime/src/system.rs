use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use openless_core::desktop_apps::DesktopAppIndex;

use serde_json::{json, Value};

use crate::{find_recording, required_str, Host};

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

fn pick_via_cli_dialog(picker: Picker<'_>) -> Result<Option<PathBuf>, String> {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
    let (kde, gnome): (Vec<String>, Vec<String>) = match picker {
        Picker::Directory { title } => (
            vec![
                "--title".into(),
                title.into(),
                "--getexistingdirectory".into(),
                home.clone(),
            ],
            vec![
                "--file-selection".into(),
                "--directory".into(),
                format!("--title={title}"),
                format!("--filename={home}/"),
            ],
        ),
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
    for (program, args) in [("kdialog", kde), ("zenity", gnome)] {
        match Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .output()
        {
            Ok(Output { status, stdout, .. }) => {
                return selection(status.code().unwrap_or(-1), &stdout)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("Cannot open file picker: {error}")),
        }
    }
    Err("No native file picker is installed (install kdialog or zenity)".into())
}

pub fn app_icons(names: impl IntoIterator<Item = String>) -> BTreeMap<String, String> {
    let requested: Vec<String> = names.into_iter().take(64).collect();
    if requested.is_empty() {
        return BTreeMap::new();
    }
    app_icons_for_dirs(&requested, &DesktopAppIndex::default_dirs())
}

/// Resolve every requested name/id through the generic `.desktop` index first,
/// so localized display names (`谷歌浏览器`, `Visual Studio Code`), process
/// names (`google-chrome`), `linux:`-prefixed ids and desktop stems all reach
/// the same canonical entry and its `Icon=` value.
fn app_icons_for_dirs(requested: &[String], dirs: &[PathBuf]) -> BTreeMap<String, String> {
    let index = DesktopAppIndex::from_dirs(dirs);
    let mut result = BTreeMap::new();
    for key in requested {
        let Some(app) = index.resolve(key) else {
            continue;
        };
        let Some(icon) = app
            .icon
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            continue;
        };
        let Some(data) = icon_data_uri(icon, dirs) else {
            continue;
        };
        result.entry(key.clone()).or_insert(data);
    }
    result
}

fn icon_data_uri(icon: &str, dirs: &[PathBuf]) -> Option<String> {
    let mut paths = Vec::new();
    if Path::new(icon).is_absolute() {
        paths.push(PathBuf::from(icon));
    } else if !icon.contains(['/', '\\']) && !icon.starts_with('.') {
        let name = icon.trim_end_matches(".png");
        for dir in dirs {
            for size in ["64x64", "48x48", "128x128", "32x32"] {
                paths.push(dir.join(format!("icons/hicolor/{size}/apps/{name}.png")));
            }
            paths.push(dir.join(format!("pixmaps/{name}.png")));
        }
    }
    for file in paths {
        let metadata = match std::fs::metadata(&file) {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        if !metadata.is_file() || metadata.len() > 1024 * 1024 {
            continue;
        }
        let Ok(bytes) = std::fs::read(&file) else {
            continue;
        };
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            continue;
        }
        return Some(format!(
            "data:image/png;base64,{}",
            crate::base64_encode(&bytes)
        ));
    }
    None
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
                uuid::Uuid::parse_str(id).map_err(|_| "Invalid recording session ID")?;
                let entry = backend
                    .list_history()
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .find(|entry| entry.id == id)
                    .ok_or("History entry not found")?;
                let source =
                    find_recording(backend.data_dir(), id).ok_or("Recording archive not found")?;
                let file_name = format!("openless-recording-{id}.wav");
                let configured = backend.get_preferences().quick_note_export_directory;
                let destination = if entry.source == openless_core::HistorySource::QuickNote
                    && !configured.trim().is_empty()
                {
                    let directory = PathBuf::from(configured.trim());
                    if !directory.is_absolute() {
                        return Err("Export directory must be absolute".into());
                    }
                    std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
                    directory.join(file_name)
                } else {
                    pick(Picker::Save {
                        file_name: &file_name,
                        filter: "WAV audio (*.wav)",
                    })?
                    .ok_or("user cancelled")?
                };
                let bytes = std::fs::read(source).map_err(|e| e.to_string())?;
                let saved = openless_linux_host::atomic_save(&destination, &bytes)
                    .map_err(|e| e.to_string())?;
                Ok(json!(saved))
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
            cloud_sync_status_cache: Mutex::new(None),
            shortcut_recording_active: Default::default(),
            host_events: events,
            selection_preview_pending: Default::default(),
            voice_edit: Arc::new(crate::voice_edit::VoiceEdit::default()),
            text_access: Default::default(),
            insertion_priority: Default::default(),
            overlay_priority: Default::default(),
            active_app_priority: Default::default(),
            selection_priority: Default::default(),
            global_shortcuts: Default::default(),
            x11_hotkeys_active: Default::default(),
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
    fn localized_and_alias_names_resolve_to_the_same_desktop_icon() {
        let base = std::env::temp_dir().join(format!(
            "openless-app-icons-{}",
            uuid::Uuid::new_v4()
        ));
        let share = base.join("share");
        let apps = share.join("applications");
        std::fs::create_dir_all(&apps).unwrap();
        std::fs::write(
            apps.join("google-chrome.desktop"),
            "[Desktop Entry]\nName=Google Chrome\nName[zh_CN]=谷歌浏览器\nIcon=google-chrome\nExec=/usr/bin/google-chrome-stable %U\nStartupWMClass=google-chrome\n",
        )
        .unwrap();
        std::fs::write(
            apps.join("com.google.Chrome.desktop"),
            "[Desktop Entry]\nName=Google Chrome\nName[zh_CN]=谷歌浏览器\nIcon=google-chrome\nExec=/usr/bin/google-chrome-stable %U\nStartupWMClass=google-chrome\nNoDisplay=true\n",
        )
        .unwrap();
        std::fs::write(
            apps.join("org.gnome.TextEditor.desktop"),
            "[Desktop Entry]\nName=Text Editor\nName[zh_CN]=文本编辑器\nIcon=org.gnome.TextEditor\nExec=gnome-text-editor %U\nStartupWMClass=org.gnome.TextEditor\n",
        )
        .unwrap();
        let icon = share.join("icons/hicolor/64x64/apps");
        std::fs::create_dir_all(&icon).unwrap();
        let png = b"\x89PNG\r\n\x1a\nfixture-icon";
        std::fs::write(icon.join("google-chrome.png"), png).unwrap();
        std::fs::write(icon.join("org.gnome.TextEditor.png"), png).unwrap();
        let requested = vec![
            "谷歌浏览器".to_string(),
            "Google Chrome".to_string(),
            "linux:google-chrome".to_string(),
            "com.google.Chrome".to_string(),
            "文本编辑器".to_string(),
            "linux:org.gnome.TextEditor".to_string(),
            "no-such-app".to_string(),
        ];
        let icons = app_icons_for_dirs(&requested, &[share]);
        assert!(!icons.contains_key("no-such-app"));
        for key in &requested[..6] {
            let data = icons
                .get(key)
                .unwrap_or_else(|| panic!("localized/alias key {key} must resolve to icon"));
            assert!(data.starts_with("data:image/png;base64,"), "{key}");
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}
