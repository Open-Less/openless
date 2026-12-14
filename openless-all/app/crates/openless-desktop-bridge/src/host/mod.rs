mod dispatch;
mod helpers;
mod policy;
mod shortcut;
mod transport;

pub use helpers::{owns_process, track_helper, HelperLease};
pub(crate) use transport::{receive, send};

use dispatch::{
    debug_asr_hotwords, guide_progress, history_learning, read_channel_credentials, save_rule,
    save_typography, usage_history,
};
use policy::{allowed, invalidations};
use shortcut::ShortcutSession;
use transport::{enqueue, read_request, until_midnight};

use crate::{Message, Request, VERSION};
use openless_core::{BackendEventKind, EventRecvError, OpenLessBackend};
use serde_json::Value;
use std::collections::VecDeque;
use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::process::{Child, Command};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};

pub(super) type Dispatch = dyn Fn(&str, &Value) -> Result<Value, String> + Send + Sync;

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
                "debug_asr_hotwords" => debug_asr_hotwords(&request.args),
                "export_error_log" => {
                    let ts = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S");
                    let name = format!("openless-{ts}.log");
                    handler(
                        "pick_error_log_target",
                        &serde_json::json!({"fileName": name}),
                    )
                    .and_then(|selection| {
                        let Some(path) = selection.as_str().filter(|p| !p.is_empty()) else {
                            return Ok(Value::Null);
                        };
                        handler("export_error_log", &serde_json::json!({"targetPath": path}))
                            .map(|_| Value::String(path.to_owned()))
                    })
                }
                "read_channel_credentials" => {
                    Handle::current().block_on(read_channel_credentials(&core, &request.args))
                }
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
