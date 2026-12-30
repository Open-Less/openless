use openless_core::{DictationPhase, DictationStateSnapshot};
use serde_json::{json, Value};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn phase(state: &DictationStateSnapshot) -> &'static str {
    use DictationPhase::*;
    match state.phase {
        Idle => "idle",
        Starting => "starting",
        Recording => "recording",
        Transcribing | Polishing | Inserting => "processing",
        Completed => "completed",
        Cancelled => "cancelled",
        Failed => "failed",
    }
}

fn frame(event: &str, seq: u64, state: &DictationStateSnapshot) -> Value {
    json!({
        "schema_version": 1, "event": event, "seq": seq,
        "timestamp_ms": SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64,
        "session_id": state.session_id.map(|id| id.to_string()), "phase": phase(state),
    })
}

fn connected(stream: &UnixStream) -> bool {
    let mut byte = 0u8;
    let result = unsafe {
        libc::recv(
            stream.as_raw_fd(),
            (&mut byte as *mut u8).cast(),
            1,
            libc::MSG_PEEK | libc::MSG_DONTWAIT,
        )
    };
    result > 0 || (result < 0 && io::Error::last_os_error().kind() == io::ErrorKind::WouldBlock)
}

pub(super) fn serve(stream: &mut UnixStream, host: &crate::Host) -> io::Result<()> {
    let backend = host
        .backend
        .as_ref()
        .ok_or_else(|| io::Error::other("backend unavailable"))?;
    let runtime = host
        .runtime
        .as_ref()
        .ok_or_else(|| io::Error::other("runtime unavailable"))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut subscription = backend.subscribe();
    let initial = backend.snapshot().dictation;
    let replay = backend.replay_events_after(0);
    let mut state = replay
        .events
        .iter()
        .rev()
        .find_map(|event| match &event.kind {
            openless_core::BackendEventKind::DictationStateChanged(state) => Some(state.clone()),
            _ => None,
        })
        .unwrap_or(initial);
    let mut seq = replay.latest_sequence;
    super::ctl::write_json_line(stream, &frame("snapshot", seq, &state))?;
    while !host.shutdown.is_requested() && connected(stream) {
        match runtime.block_on(async {
            tokio::time::timeout(Duration::from_millis(250), subscription.recv()).await
        }) {
            Ok(Ok(event)) if event.sequence > seq => {
                seq = event.sequence;
                if let openless_core::BackendEventKind::DictationStateChanged(next) = event.kind {
                    let changed =
                        phase(&state) != phase(&next) || state.session_id != next.session_id;
                    state = next;
                    if changed {
                        super::ctl::write_json_line(stream, &frame(phase(&state), seq, &state))?;
                    }
                }
            }
            Ok(Err(openless_core::EventRecvError::Lagged(dropped))) => {
                let mut notice = frame("lagged", seq, &state);
                notice["dropped"] = json!(dropped);
                super::ctl::write_json_line(stream, &notice)?;
                let current = backend.snapshot().dictation;
                let replay = backend.replay_events_after(0);
                state = replay
                    .events
                    .iter()
                    .rev()
                    .find_map(|event| match &event.kind {
                        openless_core::BackendEventKind::DictationStateChanged(state) => {
                            Some(state.clone())
                        }
                        _ => None,
                    })
                    .unwrap_or(current);
                seq = replay.latest_sequence;
                super::ctl::write_json_line(stream, &frame("snapshot", seq, &state))?;
            }
            Ok(Err(openless_core::EventRecvError::Closed)) => break,
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn test_host(dir: &std::path::Path) -> std::sync::Arc<crate::Host> {
        let backend = openless_core::OpenLessBackend::new(
            openless_core::BackendConfig {
                data_dir: dir.to_owned(),
                ..openless_core::BackendConfig::for_profile(
                    openless_linux_host::default_linux_platform_profile(),
                )
            },
            openless_core::BackendDependencies::unsupported(),
        )
        .unwrap();
        let (host_events, _) = tokio::sync::mpsc::channel(16);
        std::sync::Arc::new(crate::Host {
            headless: true,
            shutdown: Default::default(),
            ask: None,
            backend: Some(std::sync::Arc::new(backend)),
            runtime: Some(std::sync::Arc::new(tokio::runtime::Runtime::new().unwrap())),
            settings_runtime: None,
            cloud_sync_status_cache: Default::default(),
            shortcut_recording_active: Default::default(),
            host_events,
            selection_preview_pending: Default::default(),
            voice_edit: Default::default(),
            text_access: Default::default(),
            insertion_priority: Default::default(),
            overlay_priority: Default::default(),
            active_app_priority: Default::default(),
            selection_priority: Default::default(),
            global_shortcuts: Default::default(),
            x11_hotkeys_active: Default::default(),
            mic_monitor: Default::default(),
        })
    }

    #[test]
    fn unix_stream_snapshot_transitions_and_disconnect() {
        use std::io::BufRead;
        let dir = std::env::temp_dir().join(format!("openless-hook-test-{}", uuid::Uuid::new_v4()));
        let host = test_host(&dir);
        let (server, mut client) = UnixStream::pair().unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let send_buffer: libc::c_int = 1024;
        assert_eq!(
            unsafe {
                libc::setsockopt(
                    server.as_raw_fd(),
                    libc::SOL_SOCKET,
                    libc::SO_SNDBUF,
                    (&send_buffer as *const libc::c_int).cast(),
                    std::mem::size_of_val(&send_buffer) as _,
                )
            },
            0
        );
        let serving = host.clone();
        let socket_dir = dir.join("runtime");
        let (_listener, lease) = crate::ctl::transport::bind(&socket_dir.join("ctl.sock")).unwrap();
        let worker = std::thread::spawn(move || crate::ctl::handle_client(server, serving, lease));
        crate::ctl::write_json_line(&mut client, &json!({"cmd": "events"})).unwrap();
        let mut reader = std::io::BufReader::new(client);
        let mut read = || {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            serde_json::from_str::<Value>(&line).unwrap()
        };
        let snapshot = read();
        assert_eq!(snapshot["event"], "snapshot");
        assert_eq!(snapshot["phase"], "idle");
        let id = openless_core::SessionId::new();
        let mut previous = snapshot["seq"].as_u64().unwrap();
        for (phase, expected) in [
            (DictationPhase::Starting, "starting"),
            (DictationPhase::Recording, "recording"),
            (DictationPhase::Transcribing, "processing"),
            (DictationPhase::Completed, "completed"),
            (DictationPhase::Cancelled, "cancelled"),
            (DictationPhase::Failed, "failed"),
            (DictationPhase::Idle, "idle"),
        ] {
            host.backend.as_ref().unwrap().event_publisher().publish(
                Some(id),
                openless_core::BackendEventKind::DictationStateChanged(DictationStateSnapshot {
                    phase,
                    session_id: Some(id),
                    message: Some("DO NOT LEAK".into()),
                    ..Default::default()
                }),
            );
            let value = read();
            assert_eq!(value["event"], expected);
            assert_eq!(value["session_id"], id.to_string());
            let seq = value["seq"].as_u64().unwrap();
            assert!(seq > previous);
            previous = seq;
            assert!(!value.to_string().contains("LEAK"));
        }
        let publisher = host.backend.as_ref().unwrap().event_publisher();
        for n in 0..20_000 {
            publisher.publish(
                Some(id),
                openless_core::BackendEventKind::DictationStateChanged(DictationStateSnapshot {
                    phase: if n % 2 == 0 {
                        DictationPhase::Starting
                    } else {
                        DictationPhase::Recording
                    },
                    session_id: Some(id),
                    ..Default::default()
                }),
            );
        }
        let mut lagged = false;
        for _ in 0..1000 {
            let value = read();
            if value["event"] == "lagged" {
                assert!(value["dropped"].as_u64().unwrap() > 0);
                lagged = true;
                assert_eq!(read()["event"], "snapshot");
                break;
            }
        }
        assert!(lagged, "slow subscribers receive an explicit lag notice");
        drop(read);
        drop(reader);
        worker.join().unwrap();
        drop(host);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn hook_schema_is_allowlisted_and_processing_is_coalesced() {
        let mut state = DictationStateSnapshot {
            session_id: Some(openless_core::SessionId::new()),
            message: Some("secret transcript / credential / document".into()),
            ..Default::default()
        };
        for (internal, external) in [
            (DictationPhase::Idle, "idle"),
            (DictationPhase::Starting, "starting"),
            (DictationPhase::Recording, "recording"),
            (DictationPhase::Transcribing, "processing"),
            (DictationPhase::Polishing, "processing"),
            (DictationPhase::Inserting, "processing"),
            (DictationPhase::Completed, "completed"),
            (DictationPhase::Cancelled, "cancelled"),
            (DictationPhase::Failed, "failed"),
        ] {
            state.phase = internal;
            let value = frame(external, 42, &state);
            assert_eq!(value["schema_version"], 1);
            assert_eq!(value["phase"], external);
            assert_eq!(value["seq"], 42);
            assert!(value["timestamp_ms"].as_u64().unwrap() > 0);
            assert_eq!(value.as_object().unwrap().len(), 6);
            assert!(!value.to_string().contains("secret"));
        }
    }
}
