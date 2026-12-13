use crate::{checked_size, Message, Request, VERSION};
use openless_core::{BackendEventKind, EventRecvError, OpenLessBackend};
use serde_json::Value;
use std::collections::VecDeque;
use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};

type Dispatch = dyn Fn(&str, &Value) -> Result<Value, String> + Send + Sync;

static HELPERS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// A renderer is part of the application for the lifetime of its private pipe.
/// The process name alone cannot distinguish a different OpenLess installation.
#[must_use]
pub struct HelperLease(u32);

pub fn track_helper(pid: u32) -> HelperLease {
    HELPERS
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .push(pid);
    HelperLease(pid)
}

impl Drop for HelperLease {
    fn drop(&mut self) {
        let mut helpers = HELPERS.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(index) = helpers.iter().position(|pid| *pid == self.0) {
            helpers.swap_remove(index);
        }
    }
}

pub fn owns_process(pid: u32) -> bool {
    pid == std::process::id()
        || HELPERS
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .contains(&pid)
}

fn allowed(command: &str) -> bool {
    #[cfg(all(target_os = "linux", feature = "linux-host"))]
    if matches!(
        command,
        "get_linux_input_plugin_status"
            | "get_linux_global_shortcuts_status"
            | "enable_linux_global_shortcuts"
            | "disable_linux_global_shortcuts"
            | "get_linux_text_access_status"
            | "enable_linux_text_access"
            | "disable_linux_text_access"
            | "get_linux_ibus_status"
            | "enable_linux_ibus"
            | "disable_linux_ibus"
            | "get_linux_remote_desktop_status"
            | "enable_linux_remote_desktop"
            | "disable_linux_remote_desktop"
            | "check_network"
            | "set_qa_hotkey"
    ) {
        return true;
    }
    matches!(
        command,
        "get_desktop_onboarding_state"
            | "save_desktop_guide_progress"
            | "desktop_tutorial_video"
            | "desktop_tutorial_poster"
            | "desktop_about"
            | "desktop_set_typography"
            | "desktop_check_update"
            | "desktop_update_status"
            | "desktop_update_action"
            | "desktop_deepseek_status"
            | "desktop_deepseek_save"
            | "desktop_model_catalog"
            | "desktop_model_action"
            | "desktop_model_download"
            | "desktop_model_cancel"
            | "set_desktop_onboarding_finished"
            | "history"
            | "usage_history"
            | "begin_history_learning"
            | "submit_history_learning"
            | "accept_history_learning"
            | "cancel_history_learning"
            | "read_history_reference_image"
            | "delete_history_reference_image"
            | "pick_quick_note_directory"
            | "get_activity_stats"
            | "get_activity_apps"
            | "get_activity_app_icons"
            | "get_service_usage"
            | "clear_service_usage"
            | "delete_history_entry"
            | "clear_history"
            | "export_audio_recording"
            | "recording_playback"
            | "retranscribe_recording"
            | "repolish"
            | "apply_quick_note_repolish"
            | "get_settings_snapshot"
            | "update_setting_fields"
            | "get_platform_capabilities"
            | "get_hotkey_status"
            | "set_shortcut_recording_active"
            | "get_update_channel"
            | "set_update_channel"
            | "get_remote_input_status"
            | "regenerate_remote_pin"
            | "list_microphone_devices"
            | "preview_recording_cue"
            | "check_accessibility_permission"
            | "check_microphone_permission"
            | "request_accessibility_permission"
            | "request_microphone_permission"
            | "open_system_settings"
            | "plugin:autostart|disable"
            | "plugin:autostart|enable"
            | "plugin:autostart|is_enabled"
            | "set_dictation_hotkey"
            | "set_open_app_hotkey"
            | "set_quick_note_hotkey"
            | "set_selection_polish_hotkey"
            | "set_skip_auto_style_hotkey"
            | "set_switch_style_hotkey"
            | "set_style_pack_hotkeys"
            | "set_translation_hotkey"
            | "ask_window_open"
            | "voice_edit_window_open"
            | "ask_get_entry_settings"
            | "ask_set_entry_settings"
            | "ask_get_context_permission"
            | "ask_set_context_permission"
            | "ask_get_read_permissions"
            | "ask_set_read_permissions"
            | "list_vocab"
            | "pick_vocab_file"
            | "pick_style_pack_icon"
            | "update_vocab"
            | "remove_vocab"
            | "set_vocab_enabled"
            | "list_vocab_groups"
            | "list_vocab_presets"
            | "write_vocab_group"
            | "set_active_vocab_group"
            | "append_vocab_phrases"
            | "delete_vocab_group"
            | "list_pending_corrections"
            | "accept_pending_correction"
            | "reject_pending_correction"
            | "list_correction_rules"
            | "add_correction_rule"
            | "save_correction_rule"
            | "remove_correction_rule"
            | "set_correction_rule_enabled"
            | "list_style_packs"
            | "set_active_style_pack"
            | "set_style_pack_enabled"
            | "read_style_pack_icon"
            | "set_style_pack_icon"
            | "get_input_app_icons"
            | "save_style_pack"
            | "create_style_pack_from_template"
            | "delete_style_pack"
            | "reset_builtin_style_pack"
            | "preview_style_pack_runtime"
            | "import_style_pack_from_zip"
            | "export_style_pack_to_zip"
            | "get_app_style_routing"
            | "set_app_style_assignment"
            | "refresh_app_style_catalog"
            | "clear_input_app_history"
            | "marketplace_auth_status"
            | "marketplace_logout"
            | "marketplace_list"
            | "marketplace_detail"
            | "marketplace_install"
            | "marketplace_like"
            | "marketplace_delete"
            | "marketplace_my_likes"
            | "marketplace_my_packs"
            | "marketplace_upload"
            | "marketplace_download"
            | "github_device_flow_start"
            | "github_device_flow_poll"
            | "github_device_flow_cancel"
            | "get_credentials"
            | "get_search_settings"
            | "save_search_settings"
            | "experimental_asr_status"
            | "experimental_asr_set_enabled"
            | "experimental_asr_delete"
            | "experimental_asr_acknowledge"
            | "set_credential"
            | "list_provider_descriptors"
            | "list_provider_models"
            | "validate_provider_credentials"
            | "list_channels"
            | "create_channel"
            | "rename_channel"
            | "set_channel_provider_type"
            | "reorder_channels"
            | "delete_channel"
            | "set_channel_enabled"
            | "record_channel_test"
            | "set_active_asr_provider"
            | "set_active_llm_provider"
            | "set_active_omni_provider"
            | "siwc_action"
            | "siwc_models"
            | "siwc_status"
            | "cloud_sync_e2ee_status"
            | "cloud_sync_e2ee_claim_setup_prompt"
            | "cloud_sync_e2ee_refresh_backup_metadata"
            | "cloud_sync_e2ee_get_ui_preferences_snapshot"
            | "cloud_sync_e2ee_set_ui_preferences_checked"
            | "cloud_sync_e2ee_configure_server"
            | "cloud_sync_e2ee_change_password"
            | "set_remote_locale"
            | "cloud_sync_e2ee_sign_in_with_token"
            | "cloud_sync_e2ee_sign_out"
            | "cloud_sync_e2ee_prepare_enable"
            | "cloud_sync_e2ee_create"
            | "cloud_sync_e2ee_unlock"
            | "cloud_sync_e2ee_lock"
            | "cloud_sync_e2ee_sync_now"
            | "cloud_sync_e2ee_set_enabled"
            | "cloud_sync_e2ee_preview_restore"
            | "cloud_sync_e2ee_apply_restore"
            | "cloud_sync_e2ee_delete_remote"
            | "cloud_sync_e2ee_cancel"
    )
}

#[derive(Default)]
struct WindowSlot {
    generation: u64,
    signals: Option<mpsc::UnboundedSender<Message>>,
    stop: Option<oneshot::Sender<()>>,
    failed: bool,
}

pub struct NativeWindow {
    runtime: Handle,
    executable: PathBuf,
    locale: String,
    backend: Arc<OpenLessBackend>,
    dispatch: Arc<Dispatch>,
    slot: Arc<Mutex<WindowSlot>>,
    fallback: Arc<dyn Fn() + Send + Sync>,
    shortcut_owner: Arc<Mutex<Option<String>>>,
}

impl NativeWindow {
    pub fn new(
        runtime: Handle,
        executable: PathBuf,
        locale: String,
        backend: Arc<OpenLessBackend>,
        dispatch: impl Fn(&str, &Value) -> Result<Value, String> + Send + Sync + 'static,
        fallback: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self {
            runtime,
            executable,
            locale,
            backend,
            dispatch: Arc::new(dispatch),
            slot: Arc::default(),
            fallback: Arc::new(fallback),
            shortcut_owner: Arc::default(),
        }
    }

    pub fn show(&self) -> io::Result<()> {
        let mut slot = self.slot.lock().unwrap_or_else(|error| error.into_inner());
        if slot.failed {
            return Err(io::Error::other(
                "desktop helper unavailable for this session",
            ));
        }
        if slot
            .signals
            .as_ref()
            .is_some_and(|sender| sender.send(Message::Focus).is_ok())
        {
            return Ok(());
        }
        let _guard = self.runtime.enter();
        let mut command = Command::new(&self.executable);
        #[cfg(windows)]
        command.creation_flags(0x08000000);
        let child = command
            .arg("--desktop")
            .env_remove("OPENLESS_QT_NATIVE_TOKEN")
            .env_remove("OPENLESS_HOST_TOKEN")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .inspect_err(|_| slot.failed = true)?;
        let (sender, receiver) = mpsc::unbounded_channel();
        let (stop, stopped) = oneshot::channel();
        let helper = child.id().map(track_helper);
        slot.generation += 1;
        let generation = slot.generation;
        slot.signals = Some(sender);
        slot.stop = Some(stop);
        let owner = Arc::downgrade(&self.slot);
        let backend = self.backend.clone();
        let dispatch = self.dispatch.clone();
        let locale = self.locale.clone();
        let fallback = self.fallback.clone();
        let shortcut_owner = self.shortcut_owner.clone();
        self.runtime.spawn(async move {
            // Dropping the sender on stop/replacement cancels even startup and
            // blocked pipe waits. Do not keep the owning NativeWindow alive here.
            let result = tokio::select! {
                biased;
                _ = stopped => Ok(()),
                result = serve(child, receiver, backend, dispatch, locale, shortcut_owner) => result,
            };
            drop(helper);
            let Some(owner) = owner.upgrade() else { return };
            {
                let mut slot = owner.lock().unwrap_or_else(|error| error.into_inner());
                if slot.generation != generation { return; }
                slot.signals = None;
                slot.stop = None;
                slot.failed = result.is_err();
            }
            if let Err(error) = result {
                log::warn!("desktop window closed: {error}");
                fallback();
            }
        });
        Ok(())
    }

    pub fn fn_pressed(&self) {
        let owner = self
            .shortcut_owner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let Some(owner) = owner else { return };
        let slot = self.slot.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(sender) = &slot.signals {
            let _ = sender.send(Message::FnPressed { owner });
        }
    }

    pub fn stop(&self) {
        let mut slot = self.slot.lock().unwrap_or_else(|error| error.into_inner());
        slot.generation += 1;
        slot.stop = None;
        slot.signals = None;
    }
}

struct ShortcutSession {
    dispatch: Arc<Dispatch>,
    shared_owner: Arc<Mutex<Option<String>>>,
    owner: Option<String>,
}

impl ShortcutSession {
    fn set(&mut self, args: &Value) -> Result<Value, String> {
        let active = args["active"].as_bool().ok_or("missing active")?;
        let owner = args["owner"]
            .as_str()
            .filter(|owner| !owner.is_empty())
            .ok_or("missing owner")?;
        let mut current = self
            .shared_owner
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if active {
            if current.as_deref().is_some_and(|current| current != owner) {
                return Err("Another shortcut editor is active".into());
            }
            *current = Some(owner.to_owned());
            self.owner = Some(owner.to_owned());
        } else if current.as_deref().is_some_and(|current| current != owner)
            || self.owner.as_deref() != Some(owner)
        {
            return Ok(Value::Null);
        }
        let result = (self.dispatch)("set_shortcut_recording_active", args);
        if !active || result.is_err() {
            *current = None;
            if result.is_ok() {
                self.owner = None;
            }
        }
        result
    }
}

impl Drop for ShortcutSession {
    fn drop(&mut self) {
        let Some(owner) = self.owner.take() else {
            return;
        };
        let dispatch = self.dispatch.clone();
        let shared_owner = self.shared_owner.clone();
        tokio::task::spawn_blocking(move || {
            let mut current = shared_owner
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if current.is_none() || current.as_ref() == Some(&owner) {
                let args = serde_json::json!({"active":false,"owner":owner});
                if let Err(error) = dispatch("set_shortcut_recording_active", &args) {
                    log::warn!("desktop shortcut release failed: {error}");
                }
                *current = None;
            }
        });
    }
}

fn invalidations(event: &BackendEventKind) -> &'static [&'static str] {
    match event {
        BackendEventKind::BackendStarted | BackendEventKind::CloudSyncRestoreCompleted(_) => &["*"],
        BackendEventKind::PreferencesChanged(_) => &["get_settings_snapshot"],
        BackendEventKind::HistoryChanged(_) => &[
            "history",
            "usage_history",
            "get_activity_stats",
            "get_activity_apps",
            "get_activity_app_icons",
            "get_service_usage",
        ],
        BackendEventKind::VocabularyChanged(_)
        | BackendEventKind::VocabularySuggestionsChanged(_) => &[
            "list_vocab",
            "list_vocab_groups",
            "list_correction_rules",
            "list_pending_corrections",
        ],
        BackendEventKind::StylePacksChanged(_) => &["list_style_packs", "get_app_style_routing"],
        BackendEventKind::CredentialsChanged(_) => {
            &["get_credentials", "list_channels", "get_search_settings"]
        }
        BackendEventKind::LocalAsrEngineChanged(_) => &["experimental_asr_status", "list_channels"],
        BackendEventKind::MicrophoneDevicesChanged => &["list_microphone_devices"],
        BackendEventKind::PermissionChanged(_) => &[
            "check_microphone_permission",
            "check_accessibility_permission",
        ],
        BackendEventKind::HotkeyStatusChanged(_) => &["get_hotkey_status"],
        BackendEventKind::RemoteInputStatusChanged(_) => &["get_remote_input_status"],
        BackendEventKind::CloudSyncStateChanged(_) => &["cloud_sync_e2ee_status"],
        _ => &[],
    }
}

pub(super) async fn receive(input: &mut ChildStdout) -> io::Result<Request> {
    let mut body = vec![0; checked_size(input.read_u32().await? as usize)?];
    input.read_exact(&mut body).await?;
    Ok(serde_json::from_slice(&body)?)
}

pub(super) async fn send(output: &mut ChildStdin, message: Message) -> io::Result<()> {
    let mut body = serde_json::to_vec(&message)?;
    if body.len() > crate::MAX_FRAME {
        if let Message::Reply { id, .. } = message {
            body = serde_json::to_vec(&Message::Reply {
                id,
                result: Err("Desktop response exceeds the size limit".into()),
            })?;
        }
    }
    output.write_u32(checked_size(body.len())? as u32).await?;
    output.write_all(&body).await
}

fn until_midnight() -> Duration {
    let now = chrono::Local::now();
    now.date_naive()
        .succ_opt()
        .and_then(|date| date.and_hms_opt(0, 0, 0))
        .and_then(|time| time.and_local_timezone(chrono::Local).earliest())
        .and_then(|midnight| (midnight - now).to_std().ok())
        .unwrap_or(Duration::from_secs(3600))
}

async fn read_request(mut input: ChildStdout) -> (ChildStdout, io::Result<Request>) {
    let result = receive(&mut input).await;
    (input, result)
}

async fn enqueue(output: &mpsc::Sender<Message>, message: Message) -> io::Result<()> {
    tokio::time::timeout(Duration::from_secs(12), output.send(message))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "desktop output queue stalled"))?
        .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "desktop writer closed"))
}

async fn serve(
    mut child: Child,
    mut signals: mpsc::UnboundedReceiver<Message>,
    backend: Arc<OpenLessBackend>,
    dispatch: Arc<Dispatch>,
    locale: String,
    shortcut_owner: Arc<Mutex<Option<String>>>,
) -> io::Result<()> {
    let shortcut = Arc::new(tokio::sync::Mutex::new(ShortcutSession {
        dispatch: dispatch.clone(),
        shared_owner: shortcut_owner,
        owner: None,
    }));
    let mut events = backend.subscribe();
    let input = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("missing desktop stdout"))?;
    let mut pipe = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("missing desktop stdin"))?;
    if !backend.snapshot().running {
        let started = tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                match events.recv().await {
                    Ok(event) if matches!(event.kind, BackendEventKind::BackendStarted) => {
                        return true
                    }
                    Err(EventRecvError::Closed) => return false,
                    Err(EventRecvError::Lagged(_)) if backend.snapshot().running => return true,
                    _ => {}
                }
            }
        });
        if !matches!(started.await, Ok(true)) {
            return Err(io::Error::other("desktop backend startup did not complete"));
        }
    }
    // One ordered writer. A stalled child cannot suspend the reactor forever,
    // and a partial frame timeout ends the connection rather than retrying bytes.
    let (output, mut outgoing) = mpsc::channel::<Message>(16);
    let mut writer = tokio::task::JoinSet::new();
    writer.spawn(async move {
        while let Some(message) = outgoing.recv().await {
            tokio::time::timeout(Duration::from_secs(12), send(&mut pipe, message))
                .await
                .map_err(|_| {
                    io::Error::new(io::ErrorKind::TimedOut, "desktop stopped reading")
                })??;
        }
        Ok::<(), io::Error>(())
    });
    let mut today = chrono::Local::now().date_naive();
    // Subscribe before reading the first snapshot so changes during startup
    // follow it on the same pipe, just like later settings invalidations.
    let (preferences, revision) = backend.settings_snapshot();
    enqueue(
        &output,
        Message::Welcome {
            version: VERSION,
            locale,
            today: today.to_string(),
            settings: serde_json::json!({ "preferences": preferences, "revision": revision }),
        },
    )
    .await?;
    let mut jobs = tokio::task::JoinSet::<Message>::new();
    let mut controls = tokio::task::JoinSet::<Message>::new();
    let mut guide = tokio::task::JoinSet::<Message>::new();
    let mut pending = VecDeque::<Request>::new();
    let mut pending_controls = VecDeque::<Request>::new();
    let mut pending_guide = VecDeque::<Request>::new();
    let mut media = crate::media::Queue::new(backend.data_dir().join("desktop-guide-media"));
    let playback = crate::playback::Playback::default();
    let mut ready = false;
    let startup = tokio::time::sleep(Duration::from_secs(12));
    let midnight = tokio::time::sleep(until_midnight());
    tokio::pin!(startup, midnight);
    // Keep a partially read frame pinned across dispatch of queued work.
    let reading = read_request(input);
    tokio::pin!(reading);
    loop {
        let request = loop {
            if controls.is_empty() {
                if let Some(request) = pending_controls.pop_front() {
                    break request;
                }
            }
            if guide.is_empty() {
                if let Some(request) = pending_guide.pop_front() {
                    break request;
                }
            }
            if jobs.len() < 4 {
                if let Some(request) = pending.pop_front() {
                    break request;
                }
            }
            tokio::select! {
                done = writer.join_next() => {
                    if let Some(result) = done { result.map_err(io::Error::other)??; }
                    return Err(io::Error::other("desktop writer stopped"));
                }
                replies = media.replies(), if !media.is_empty() => {
                    for reply in replies { enqueue(&output, reply).await?; }
                }
                reply = controls.join_next(), if !controls.is_empty() => {
                    if let Some(result) = reply { enqueue(&output, result.map_err(io::Error::other)?).await?; }
                }
                reply = guide.join_next(), if !guide.is_empty() => {
                    if let Some(result) = reply { enqueue(&output, result.map_err(io::Error::other)?).await?; }
                }
                _ = &mut startup, if !ready => return Err(io::Error::new(io::ErrorKind::TimedOut, "desktop did not render its first frame")),
                _ = &mut midnight => {
                    midnight.as_mut().reset(tokio::time::Instant::now() + until_midnight());
                    today = chrono::Local::now().date_naive();
                    enqueue(&output, Message::Today(today.to_string())).await?;
                }
                (input, received) = &mut reading, if pending.len() + pending_controls.len() + pending_guide.len() < 32 => match received {
                    Ok(request) => {
                        reading.set(read_request(input));
                        match request.command.as_str() {
                            "frame_ready" => break request,
                            "desktop_tutorial_video" | "desktop_tutorial_poster" => media.request(request),
                            "set_shortcut_recording_active" => pending_controls.push_back(request),
                            "get_desktop_onboarding_state" | "save_desktop_guide_progress" | "set_desktop_onboarding_finished" => {
                                if request.command == "set_desktop_onboarding_finished" {
                                    media.step("finish");
                                } else if let Some(step) = request.args["progress"]["step"].as_str() {
                                    media.step(step);
                                }
                                pending_guide.push_back(request);
                            }
                            _ => pending.push_back(request),
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
                        signals.close();
                        writer.abort_all();
                        drop(media);
                        drop(output);
                        let exited = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
                        return if ready && matches!(exited, Ok(Ok(status)) if status.success()) {
                            Ok(())
                        } else {
                            Err(io::Error::other("desktop renderer stopped unexpectedly"))
                        };
                    }
                    Err(error) => return Err(error),
                },
                signal = signals.recv() => {
                    let Some(message) = signal else { return Ok(()) };
                    enqueue(&output, message).await?;
                }
                reply = jobs.join_next(), if !jobs.is_empty() => {
                    if let Some(result) = reply {
                        enqueue(&output, result.map_err(io::Error::other)?).await?;
                    }
                }
                event = events.recv() => {
                    let keys = match event {
                        Ok(openless_core::BackendEvent { kind: BackendEventKind::DownloadProgress(progress), .. }) => {
                            enqueue(&output, Message::DownloadProgress(serde_json::to_value(progress)?)).await?;
                            continue;
                        }
                        Ok(openless_core::BackendEvent { kind: BackendEventKind::LocalAsrDownloadProgress(progress), .. }) => {
                            enqueue(&output, Message::LocalModelProgress(serde_json::to_value(progress)?)).await?;
                            continue;
                        }
                        Ok(openless_core::BackendEvent { kind: BackendEventKind::LocalAsrPrepareProgress(progress), .. }) => {
                            enqueue(&output, Message::LocalModelProgress(serde_json::to_value(progress)?)).await?;
                            continue;
                        }
                        Ok(event) => invalidations(&event.kind),
                        Err(EventRecvError::Lagged(_)) => &["*"][..],
                        Err(EventRecvError::Closed) => return Ok(()),
                        Err(EventRecvError::Empty) => continue,
                    };
                    if !keys.is_empty() {
                        enqueue(&output, Message::Invalidate(keys.iter().copied().map(String::from).collect())).await?;
                    }
                }
            }
        };
        if request.id == 0 && request.command == "frame_ready" && request.args == VERSION {
            // AppKit can leave a newly spawned helper behind the active app.
            // Present a requested main window once, after its first drawable exists.
            #[cfg(target_os = "macos")]
            if !ready && backend.snapshot().dictation.phase == openless_core::DictationPhase::Idle {
                enqueue(&output, Message::Focus).await?;
            }
            ready = true;
            continue;
        }
        let current_date = chrono::Local::now().date_naive();
        if current_date != today {
            today = current_date;
            enqueue(&output, Message::Today(today.to_string())).await?;
        }
        let handler = dispatch.clone();
        let core = backend.clone();
        // Record step transitions in input order, even when a user immediately
        // goes back or leaves the guide while the preceding write is in flight.
        if matches!(
            request.command.as_str(),
            "get_desktop_onboarding_state"
                | "save_desktop_guide_progress"
                | "set_desktop_onboarding_finished"
        ) {
            let id = request.id;
            guide.spawn_blocking(move || {
                let result = guide_progress(&core, &handler, &request.command, &request.args);
                Message::Reply { id, result }
            });
            continue;
        }
        let player = playback.clone();
        let capture = (request.command == "set_shortcut_recording_active")
            .then(|| shortcut.clone().try_lock_owned().ok())
            .flatten();
        let lane = if request.command == "set_shortcut_recording_active" {
            &mut controls
        } else {
            &mut jobs
        };
        lane.spawn_blocking(move || {
            let result = match request.command.as_str() {
                command if !allowed(command) => Err("Unsupported main window request".into()),
                "set_shortcut_recording_active" => capture
                    .ok_or_else(|| "Shortcut listener busy".to_owned())
                    .and_then(|mut session| session.set(&request.args)),
                "recording_playback" => player.execute(&core, &request.args),
                "desktop_about" => handler("desktop_about", &request.args).map(|mut info| {
                    // Corrupt legacy settings must not prevent the main window from opening.
                    info["typography"] = serde_json::json!(crate::typography::get(core.data_dir()).unwrap_or_default());
                    info
                }),
                "desktop_set_typography" => save_typography(&core, &handler, &request.args),

                "desktop_deepseek_status" | "desktop_deepseek_save" => Handle::current().block_on(
                    openless_core::deepseek_suite::dispatch_desktop(&core, &request.command, &request.args),
                ),
                "save_correction_rule" => save_rule(&core, &request.args),
                "pick_vocab_file" | "pick_style_pack_icon" => {
                    handler(&request.command, &Value::Null).and_then(|selection| {
                        let Some(path) = selection.as_str() else { return Ok(Value::Null) };
                        crate::imports::read(std::path::Path::new(path), &request.command)
                    })
                }
                "marketplace_download" => {
                    let name = request.args["fileName"].as_str().unwrap_or("style-pack.zip");
                    let name = name.replace(['/', '\\', '\r', '\n', ':'], "_");
                    handler("pick_style_pack_zip_target", &serde_json::json!({"fileName": name})).and_then(|selection| {
                        let Some(path) = selection.as_str().filter(|path| !path.is_empty()) else {
                            return Ok(Value::Null);
                        };
                        handler("marketplace_download", &serde_json::json!({"packId":request.args["packId"], "targetPath":path}))
                    })
                }
                "usage_history" => usage_history(&core),
                "begin_history_learning" | "submit_history_learning"
                | "accept_history_learning" | "cancel_history_learning" => {
                    history_learning(&core, &request.command, &request.args)
                }
                "import_style_pack_from_zip" | "export_style_pack_to_zip" => {
                    let exporting = request.command == "export_style_pack_to_zip";
                    let picker = if exporting {
                        "pick_style_pack_zip_target"
                    } else {
                        "pick_style_pack_zip"
                    };
                    handler(picker, &serde_json::json!({"fileName":"style-pack.zip"})).and_then(
                        |selection| {
                            let Some(path) =
                                selection.as_str().filter(|selected| !selected.is_empty())
                            else {
                                return Ok(Value::Null);
                            };
                            let args = if exporting {
                                serde_json::json!({"id":request.args["id"], "targetPath":path})
                            } else {
                                serde_json::json!({"zipPath":path})
                            };
                            handler(&request.command, &args)
                        },
                    )
                }
                "get_search_settings" | "save_search_settings" => {
                    let update =
                        (request.command == "save_search_settings").then_some(&request.args);
                    Handle::current().block_on(crate::search::settings(&core, update))
                }
                command if command.starts_with("cloud_sync_e2ee_") => {
                    crate::cloud::dispatch(&core, command, &request.args, handler.as_ref())
                }
                "list_pending_corrections" => serde_json::to_value(core.pending_corrections())
                    .map_err(|error| error.to_string()),
                "delete_vocab_group" => {
                    <openless_core::VocabPreset as serde::Deserialize>::deserialize(
                        &request.args["expected"],
                    )
                    .map_err(|error| error.to_string())
                    .and_then(|expected| {
                        core.delete_vocabulary_group(&expected)
                            .map_err(|error| error.to_string())
                    })
                    .map(|_| Value::Null)
                }
                "history" => core
                    .list_history_page(request.args["beforeId"].as_str(), 50)
                    .map_err(|error| error.to_string())
                    .and_then(|mut page| {
                        for entry in &mut page.items {
                            if let Ok(time) =
                                chrono::DateTime::parse_from_rfc3339(&entry.created_at)
                            {
                                entry.created_at = time.with_timezone(&chrono::Local).to_rfc3339();
                            }
                        }
                        serde_json::to_value(page).map_err(|error| error.to_string())
                    }),
                _ => handler(&request.command, &request.args),
            };
            Message::Reply {
                id: request.id,
                result,
            }
        });
    }
}

fn usage_history(core: &OpenLessBackend) -> Result<Value, String> {
    // recent_history_within_minutes is a 32-turn context window for polish.
    // Usage needs every retained voice record in the displayed period.
    let history = core.list_history().map_err(|error| error.to_string())?;
    let cutoff = chrono::Utc::now() - chrono::Duration::days(31);
    let mut rows = Vec::new();
    for entry in history {
        if entry.source != openless_core::HistorySource::Voice {
            continue;
        }
        let Ok(timestamp) = chrono::DateTime::parse_from_rfc3339(&entry.created_at) else {
            continue;
        };
        if timestamp < cutoff {
            continue;
        }
        rows.push(serde_json::json!({
            "source": entry.source,
            "createdAt": timestamp.with_timezone(&chrono::Local).to_rfc3339(),
            "durationMs": entry.duration_ms,
            "asrProvider": entry.asr_provider,
            "asrModel": entry.asr_model,
            "llmProvider": entry.llm_provider,
            "llmModel": entry.llm_model,
            "translationActive": entry.translation_active,
            "pipelineMode": entry.pipeline_mode,
        }));
    }
    Ok(Value::Array(rows))
}

fn save_rule(core: &OpenLessBackend, args: &Value) -> Result<Value, String> {
    let id = args["id"].as_str();
    let pattern = args["pattern"].as_str().ok_or("missing pattern")?;
    let replacement = args["replacement"].as_str().ok_or("missing replacement")?;
    let rule = core
        .save_correction_rule(
            id,
            pattern.to_owned(),
            replacement.to_owned(),
            args["enabled"].as_bool(),
        )
        .map_err(|error| error.to_string())?;
    serde_json::to_value(rule).map_err(|error| error.to_string())
}

fn guide_progress(
    core: &OpenLessBackend,
    handler: &Arc<Dispatch>,
    command: &str,
    args: &Value,
) -> Result<Value, String> {
    let path = core.data_dir().join("desktop-guide-progress.json");
    if command == "get_desktop_onboarding_state" {
        let mut state = handler(command, args)?;
        state["progress"] = match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or(Value::Null),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Value::Null,
            Err(error) => return Err(error.to_string()),
        };
        return Ok(state);
    }
    if let Some(progress) = args.get("progress") {
        let bytes = serde_json::to_vec(progress).map_err(|error| error.to_string())?;
        if progress["version"] != 1 || bytes.len() > 4096 {
            return Err("Invalid guide progress".into());
        }
        openless_core::fs_ops::write_private_atomic(&path, &bytes)
            .map_err(|error| error.to_string())?;
    }
    if command == "set_desktop_onboarding_finished" {
        return handler(command, args);
    }
    Ok(Value::Null)
}

fn history_learning(core: &OpenLessBackend, command: &str, args: &Value) -> Result<Value, String> {
    let text = |field: &str| {
        args[field]
            .as_str()
            .ok_or_else(|| format!("missing {field}"))
    };
    match command {
        "begin_history_learning" => serde_json::to_value(
            core.begin_history_learning(text("historyId")?)
                .map_err(|error| error.message)?,
        ),
        "submit_history_learning" => serde_json::to_value(
            core.submit_history_learning(
                text("token")?,
                text("correctedText")?.to_owned(),
                args["requestVocabulary"]
                    .as_bool()
                    .ok_or("missing requestVocabulary")?,
                args["requestExpression"]
                    .as_bool()
                    .ok_or("missing requestExpression")?,
            )
            .map_err(|error| error.message)?,
        ),
        "accept_history_learning" => serde_json::to_value(
            core.accept_history_learning(text("token")?, text("candidateId")?)
                .map_err(|error| error.message)?,
        ),
        "cancel_history_learning" => {
            core.cancel_history_learning(text("token")?);
            return Ok(Value::Null);
        }
        _ => return Err("Unsupported learning command".into()),
    }
    .map_err(|error| error.to_string())
}

fn save_typography(
    core: &OpenLessBackend,
    handler: &Arc<Dispatch>,
    args: &Value,
) -> Result<Value, String> {
    if cfg!(target_os = "linux") {
        return handler("set_linux_typography", args);
    }
    let bytes = serde_json::to_vec(&args["typography"]).map_err(|error| error.to_string())?;
    let value = crate::typography::parse(&bytes)?;
    let bytes = serde_json::to_vec(&value).map_err(|error| error.to_string())?;
    openless_core::fs_ops::write_private_atomic(&core.data_dir().join("typography.json"), &bytes)
        .map_err(|error| error.to_string())?;
    Ok(Value::Null)
}
