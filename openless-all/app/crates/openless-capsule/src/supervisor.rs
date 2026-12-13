use crate::{Action, Frame, HostMessage, Picker, UiMessage, MAX_LINE_BYTES, PROTOCOL_VERSION};
use std::{io, sync::{Arc, atomic::{AtomicBool, Ordering}}, time::Duration};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::watch,
};

type Display = (Frame, Option<Picker>);

pub struct CapsuleSupervisor {
    ready: Arc<AtomicBool>,
    frames: watch::Sender<Option<Display>>,
    error: watch::Receiver<Option<String>>,
}
impl CapsuleSupervisor {
    pub fn spawn(
        handle: &tokio::runtime::Handle,
        executable: std::path::PathBuf,
        on_action: Arc<dyn Fn(String, Action) + Send + Sync>,
        on_health_change: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        Self::spawn_tracked(handle, executable, on_action, on_health_change, |_| ())
    }

    pub fn spawn_tracked<Lease: Send + 'static>(
        handle: &tokio::runtime::Handle,
        executable: std::path::PathBuf,
        on_action: Arc<dyn Fn(String, Action) + Send + Sync>,
        on_health_change: Arc<dyn Fn() + Send + Sync>,
        track: fn(u32) -> Lease,
    ) -> Self {
        let (frames, receiver) = watch::channel(None);
        let (status, error) = watch::channel(None);
        let ready = Arc::new(AtomicBool::new(false));
        let handshake = ready.clone();
        let on_health: HealthCallback = Arc::new(move |error| {
            handshake.store(error.is_none(), Ordering::Release);
            if status.send_if_modified(|current| {
                if *current == error {
                    return false;
                }
                *current = error;
                true
            }) {
                on_health_change();
            }
        });
        handle.spawn(supervise(executable, receiver, on_action, on_health, ready.clone(), track));
        Self { frames, error, ready }
    }
    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }
    pub fn last_error(&self) -> Option<String> {
        self.error.borrow().clone()
    }
    pub fn present(&self, frame: Frame) {
        self.present_with_picker(frame, None);
    }
    pub fn present_with_picker(&self, mut frame: Frame, picker: Option<Picker>) {
        // Send only the readable tail, even when the recording lasts hours.
        if let Some((start, _)) = frame.transcript.char_indices().rev().nth(255) {
            frame.transcript.drain(..start);
        }
        if frame.transcript.contains(['\n', '\r']) {
            frame.transcript = frame.transcript.replace(['\n', '\r'], " ");
        }
        self.frames.send_replace(frame.visible().then_some((frame, picker)));
    }
    pub fn stop(&self) {
        self.frames.send_replace(None);
    }
}

type HealthCallback = Arc<dyn Fn(Option<String>) + Send + Sync>;

async fn read_ui(
    reader: &mut (impl AsyncBufRead + Unpin),
    bytes: &mut Vec<u8>,
) -> io::Result<Option<UiMessage>> {
    loop {
        let chunk = reader.fill_buf().await?;
        if chunk.is_empty() {
            return if bytes.is_empty() {
                Ok(None)
            } else {
                Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "incomplete capsule message",
                ))
            };
        }
        let end = chunk.iter().position(|byte| *byte == b'\n').map(|i| i + 1);
        let count = end.unwrap_or(chunk.len());
        if bytes.len() + count > MAX_LINE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "oversized capsule message",
            ));
        }
        bytes.extend_from_slice(&chunk[..count]);
        reader.consume(count);
        if end.is_some() {
            break;
        }
    }
    let result = serde_json::from_slice(bytes)
        .map(Some)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error));
    bytes.clear();
    result
}

async fn send(writer: &mut tokio::process::ChildStdin, message: HostMessage) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(&message)?;
    if bytes.len() >= MAX_LINE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "oversized capsule frame",
        ));
    }
    bytes.push(b'\n');
    tokio::time::timeout(Duration::from_secs(1), writer.write_all(&bytes)).await??;
    Ok(())
}

async fn send_latest(
    input: &mut tokio::process::ChildStdin,
    frames: &mut watch::Receiver<Option<Display>>,
) -> io::Result<bool> {
    let Some((frame, picker)) = frames.borrow_and_update().clone() else {
        return Ok(false);
    };
    let message = HostMessage::Frame {
        version: PROTOCOL_VERSION,
        frame: Box::new(frame),
        picker,
    };
    send(input, message).await?;
    Ok(true)
}

#[cfg(test)]
async fn run_instance(
    command: &mut Command,
    frames: &mut watch::Receiver<Option<Display>>,
    on_action: &Arc<dyn Fn(String, Action) + Send + Sync>,
    on_health: &HealthCallback,
) -> io::Result<()> {
    run_instance_with_handshake_timeout(
        command,
        frames,
        on_action,
        on_health,
        Duration::from_secs(5),
        |_| (),
    )
    .await
}

async fn run_instance_with_handshake_timeout<Lease: Send>(
    command: &mut Command,
    frames: &mut watch::Receiver<Option<Display>>,
    on_action: &Arc<dyn Fn(String, Action) + Send + Sync>,
    on_health: &HealthCallback,
    handshake_timeout: Duration,
    track: fn(u32) -> Lease,
) -> io::Result<()> {
    command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::inherit())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    let mut child = command.spawn()?;
    // One lease per actual process, including a mirror or a restarted helper.
    // Register before the first frame and release after the child is reaped.
    let _lease = child.id().map(track);
    let mut input = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("missing capsule stdin"))?;
    let mut output = BufReader::new(
        child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("missing capsule stdout"))?,
    );
    let mut ready = false;
    let mut message_bytes = Vec::new();
    let deadline = tokio::time::sleep(handshake_timeout);
    tokio::pin!(deadline);
    let result = async {
        loop {
            tokio::select! {
                biased;
                changed = frames.changed() => {
                    if changed.is_err() || frames.borrow().is_none() { return Ok(()); }
                    if ready && !send_latest(&mut input, frames).await? {
                        return Ok(());
                    }
                }
                message = read_ui(&mut output, &mut message_bytes) => {
                    match message? {
                        Some(UiMessage::Ready { version }) if version == PROTOCOL_VERSION && !ready => {
                            if !send_latest(&mut input, frames).await? {
                                return Ok(());
                            }
                            ready = true;
                            on_health(None);
                        }
                        Some(UiMessage::Action { version, session_id, sequence, action }) if version == PROTOCOL_VERSION && ready => {
                            let accepted = frames.borrow().as_ref().is_some_and(|(frame, picker)| {
                                frame.accepts(&session_id, sequence, action) && match action {
                                    Action::Pick { token, index } => picker.as_ref()
                                        .is_some_and(|menu| menu.token == token && index < menu.labels.len()),
                                    Action::Dismiss { token } => picker.as_ref()
                                        .is_some_and(|menu| menu.token == token),
                                    Action::OpenLanguage => picker.is_none(),
                                    _ => true,
                                }
                            });
                            if accepted { on_action(session_id, action); }
                        }
                        None => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "capsule helper exited")),
                        _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "capsule protocol mismatch")),
                    }
                }
                _ = &mut deadline, if !ready => return Err(io::Error::new(io::ErrorKind::TimedOut, "capsule handshake timed out")),
            }
        }
    }.await;
    let _ = send(
        &mut input,
        HostMessage::Shutdown {
            version: PROTOCOL_VERSION,
        },
    )
    .await;
    drop(input);
    if tokio::time::timeout(Duration::from_millis(300), child.wait())
        .await
        .is_err()
    {
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
    result
}

async fn supervise<Lease: Send>(
    executable: std::path::PathBuf,
    mut frames: watch::Receiver<Option<Display>>,
    on_action: Arc<dyn Fn(String, Action) + Send + Sync>,
    on_health: HealthCallback,
    ready: Arc<AtomicBool>,
    track: fn(u32) -> Lease,
) {
    loop {
        while frames.borrow().is_none() {
            if frames.changed().await.is_err() {
                return;
            }
        }
        let session = frames
            .borrow_and_update()
            .as_ref()
            .map(|(frame, _)| frame.session_id.clone());
        const HEALTHY_RESET_AFTER: Duration = Duration::from_secs(10);
        const MAX_RAPID_FAILURES: u32 = 2;
        let mut rapid_failures: u32 = 0;
        let mut failed = true;
        loop {
            let started_at = std::time::Instant::now();
            let result = run_instance_with_handshake_timeout(
                &mut Command::new(&executable),
                &mut frames,
                &on_action,
                &on_health,
                Duration::from_secs(5),
                track,
            )
            .await;
            ready.store(false, Ordering::Release);
            match result {
                Ok(()) => {
                    failed = false;
                    break;
                }
                Err(error) => {
                    log::warn!("[native-capsule] helper failed: {error}");
                    on_health(Some(error.to_string()));
                    // If the helper stayed healthy long enough before crashing,
                    // reset the rapid-crash counter so a rare mid-session GPU/compositor
                    // fault does not permanently wedge the capsule for the rest of the session.
                    if started_at.elapsed() >= HEALTHY_RESET_AFTER {
                        rapid_failures = 1;
                    } else {
                        rapid_failures += 1;
                    }
                    if rapid_failures >= MAX_RAPID_FAILURES {
                        break;
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
            if frames.borrow().as_ref().map(|(frame, _)| &frame.session_id) != session.as_ref() {
                failed = false;
                break;
            }
        }
        if frames.has_changed().is_err() {
            return;
        }
        if failed {
            while frames.borrow().as_ref().map(|(frame, _)| &frame.session_id) == session.as_ref() {
                if frames.changed().await.is_err() {
                    return;
                }
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn recording(session: &str, sequence: u64) -> Frame {
        Frame {
            session_id: session.into(),
            sequence,
            state: crate::CapsulePopupState {
                phase: "recording".into(),
                ..Default::default()
            },
            transcript: String::new(),
            transcript_font_size: 15.0,
            processing_count: 0,
            processing_translation: false,
            processing_session_id: None,
            labels: Default::default(),
            show_transcript: false,
            theme: Default::default(),
            leaving: false,
            bounds: None,
            interactive: true,
        }
    }

    #[tokio::test]
    async fn helper_replays_the_latest_frame_and_rejects_another_sessions_action() {
        use std::os::unix::fs::PermissionsExt;
        for phase in ["recording", "transcribing", "polishing"] {
        let script = std::env::temp_dir().join(format!(
            "openless-capsule-test-{}-{}.sh",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&script, r#"#!/bin/sh
printf '%s\n' '{"type":"ready","version":2}'
while IFS= read -r frame; do
  case "$frame" in
    *'"shutdown"'*) exit 0;;
    *'"frame"'*)
      printf '%s\n' '{"type":"action","version":2,"session_id":"old","sequence":7,"action":"cancel"}'
      printf '%s\n' '{"type":"action","version":2,"session_id":"current","sequence":7,"action":"confirm"}'
      printf '%s\n' '{"type":"action","version":2,"session_id":"background","sequence":7,"action":"confirm"}'
      printf '%s\n' '{"type":"action","version":2,"session_id":"background","sequence":7,"action":"cancel"}'
      printf '%s\n' '{"type":"action","version":2,"session_id":"current","sequence":7,"action":"cancel"}'
      ;;
  esac
done
"#).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        let (tx, mut rx) = watch::channel(Some((recording("old", 1), None)));
        let mut current = recording("current", 7);
        current.state.phase = phase.into();
        current.processing_session_id = Some("background".into());
        tx.send_replace(Some((current, None)));
        let (action_tx, mut action_rx) = tokio::sync::mpsc::unbounded_channel();
        let callback: Arc<dyn Fn(String, Action) + Send + Sync> =
            Arc::new(move |session, action| {
                let _ = action_tx.send((session, action));
            });
        let path = script.clone();
        let task = tokio::spawn(async move {
            run_instance(
                &mut Command::new(&path),
                &mut rx,
                &callback,
                &(Arc::new(|_| {}) as HealthCallback),
            )
            .await
        });
        if phase == "recording" {
        let received = tokio::time::timeout(Duration::from_secs(2), action_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(received, ("current".into(), Action::Confirm));
        }
        for expected in ["background", "current"] {
            let received = tokio::time::timeout(Duration::from_secs(2), action_rx.recv()).await.unwrap().unwrap();
            assert_eq!(received, (expected.into(), Action::Cancel));
        }
        assert!(
            action_rx.try_recv().is_err(),
            "old-session cancel must be rejected"
        );
        tx.send_replace(None);
        assert!(tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap()
            .is_ok());
        std::fs::remove_file(script).unwrap();
        }
    }

    #[tokio::test]
    async fn idle_cancels_a_helper_before_the_ready_handshake() {
        let (tx, mut rx) = watch::channel(Some((Frame {
            session_id: "one".into(),
            sequence: 1,
            state: crate::CapsulePopupState {
                phase: "recording".into(),
                ..Default::default()
            },
            transcript: String::new(),
            transcript_font_size: 15.0,
            processing_count: 0,
            processing_translation: false,
            processing_session_id: None,
            labels: Default::default(),
            show_transcript: false,
            theme: Default::default(),
            leaving: false,
            bounds: None,
            interactive: false,
        }, None)));
        let action: Arc<dyn Fn(String, Action) + Send + Sync> =
            Arc::new(|_, _| panic!("no UI action expected"));
        let task = tokio::spawn(async move {
            run_instance(
                &mut Command::new("/bin/cat"),
                &mut rx,
                &action,
                &(Arc::new(|_| {}) as HealthCallback),
            )
            .await
        });
        tokio::time::sleep(Duration::from_millis(30)).await;
        tx.send_replace(None);
        assert!(tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap()
            .is_ok());
    }
}

#[cfg(test)]
mod health_tests {
    use super::*;

    fn recording() -> Frame {
        Frame {
            session_id: "health-test".into(),
            sequence: 1,
            state: crate::CapsulePopupState {
                phase: "recording".into(),
                ..Default::default()
            },
            transcript: String::new(),
            transcript_font_size: 14.0,
            processing_count: 0,
            processing_translation: false,
            processing_session_id: None,
            labels: Default::default(),
            show_transcript: false,
            theme: Default::default(),
            leaving: false,
            bounds: None,
            interactive: true,
        }
    }

    #[tokio::test]
    async fn failed_spawn_is_reported_and_is_not_cleared_by_idle() {
        let (changed, mut changes) = tokio::sync::mpsc::unbounded_channel();
        let supervisor = CapsuleSupervisor::spawn(
            &tokio::runtime::Handle::current(),
            std::env::temp_dir().join(format!("missing-capsule-{}", std::process::id())),
            Arc::new(|_, _| panic!("failed helper must not send actions")),
            Arc::new(move || {
                let _ = changed.send(());
            }),
        );
        assert!(supervisor.last_error().is_none());
        supervisor.present(recording());
        tokio::time::timeout(Duration::from_secs(2), changes.recv())
            .await
            .unwrap()
            .unwrap();
        let failure = supervisor
            .last_error()
            .expect("spawn failure must reach the UI status");
        supervisor.stop();
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(supervisor.last_error().as_deref(), Some(failure.as_str()));
    }

    fn helper(ready: bool) -> Command {
        #[cfg(windows)]
        {
            let mut command = Command::new("cmd.exe");
            let script = if ready {
                r#"echo {"type":"ready","version":2}&more >nul"#
            } else {
                "more >nul"
            };
            command.args(["/D", "/Q", "/C"]).raw_arg(script);
            command
        }
        #[cfg(not(windows))]
        {
            let mut command = Command::new("/bin/sh");
            let script = if ready {
                r#"printf '%s\n' '{"type":"ready","version":2}'; while IFS= read -r line; do case "$line" in *'"shutdown"'*) exit 0;; esac; done"#
            } else {
                "cat >/dev/null"
            };
            command.args(["-c", script]);
            command
        }
    }

    #[tokio::test]
    async fn successful_handshake_clears_failure_and_idle_reaps_the_child() {
        let (frames, mut receiver) = watch::channel(Some((recording(), None)));
        let (status, mut health) = watch::channel(Some("previous startup failed".to_string()));
        let notify: HealthCallback = Arc::new(move |error| {
            status.send_replace(error);
        });
        let action: Arc<dyn Fn(String, Action) + Send + Sync> =
            Arc::new(|_, _| panic!("unexpected action"));
        let mut task = tokio::spawn(async move {
            run_instance_with_handshake_timeout(
                &mut helper(true),
                &mut receiver,
                &action,
                &notify,
                Duration::from_secs(15),
                |_| (),
            )
            .await
        });
        tokio::select! {
            changed = health.changed() => changed.expect("helper health channel closed before Ready"),
            result = &mut task => panic!("helper exited before Ready: {result:?}"),
            _ = tokio::time::sleep(Duration::from_secs(20)) => panic!("test helper did not report Ready within its startup budget"),
        }
        assert!(health.borrow().is_none());
        frames.send_replace(None);
        assert!(tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap()
            .is_ok());
    }

    #[tokio::test]
    async fn unresponsive_helper_times_out_without_reporting_healthy() {
        let (_frames, mut receiver) = watch::channel(Some((recording(), None)));
        let notify: HealthCallback = Arc::new(|_| panic!("no Ready means no healthy status"));
        let action: Arc<dyn Fn(String, Action) + Send + Sync> =
            Arc::new(|_, _| panic!("unexpected action"));
        let result = run_instance(&mut helper(false), &mut receiver, &action, &notify).await;
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
    }

    #[tokio::test]
    async fn partial_protocol_line_survives_a_cancelled_read() {
        let (mut writer, reader) = tokio::io::duplex(128);
        let mut reader = BufReader::new(reader);
        let mut pending = Vec::new();
        writer.write_all(br#"{"type":"ready","#).await.unwrap();
        assert!(tokio::time::timeout(
            Duration::from_millis(10),
            read_ui(&mut reader, &mut pending)
        )
        .await
        .is_err());
        writer.write_all(b"\"version\":2}\n").await.unwrap();
        assert!(matches!(
            read_ui(&mut reader, &mut pending).await.unwrap(),
            Some(UiMessage::Ready {
                version: PROTOCOL_VERSION
            })
        ));
        assert!(pending.is_empty());
    }
}
