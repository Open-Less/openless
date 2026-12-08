//! Owned, non-painting terminal capture. No terminal reads or GUI permissions.
use serde_json::{json, Value};
use std::{os::unix::net::UnixStream, sync::Arc, time::Duration};
use tokio::io::AsyncReadExt;

pub(super) fn run(stream: &mut UnixStream, host: &Arc<crate::Host>, request: &Value) -> Value {
    let (Some(backend), Some(runtime)) = (host.backend.as_ref(), host.runtime.as_ref()) else {
        return json!({"ok": false, "error": "backend unavailable"});
    };
    let cloned = match stream.try_clone() {
        Ok(socket) => socket,
        Err(_) => return json!({"ok": false, "error": "control transport unavailable"}),
    };
    if cloned.set_nonblocking(true).is_err() {
        return json!({"ok": false, "error": "control transport unavailable"});
    }
    let result = runtime.block_on(async {
        let mut peer = match tokio::net::UnixStream::from_std(cloned) { Ok(socket) => socket, Err(_) => return json!({"ok": false, "error": "control transport unavailable"}) };
        // Unlike the old CLI loop, this neither changes termios nor consumes
        // keys belonging to the foreground program. The caller owns the socket.
        let mut events = backend.subscribe();
        let options = openless_core::DictationStartOptions {
            insert_text: false,
            translation_requested: request["translate"] == true,
            output_target: if request["note"] == true { openless_core::DictationOutputTarget::QuickNote } else { openless_core::DictationOutputTarget::ForegroundApp },
            ..Default::default()
        };
        let session = match backend.start_terminal_dictation_with_feedback(options, || async {
            if request["cues"] == false { return Ok(()); }
            match tokio::task::spawn_blocking(openless_linux_host::terminal_start_cue).await {
                Ok(Ok(())) => Ok(()),
                _ => Err(openless_core::BackendError::new(openless_core::BackendErrorCode::Platform,
                    "No start cue could be played; recording was not started")),
            }
        }).await {
            Ok(session) => session,
            Err(error) => return json!({"ok": false, "error": error.to_string()}),
        };
        let deadline = tokio::time::sleep(Duration::from_secs(30 * 60));
        tokio::pin!(deadline);
        let stalled = tokio::time::sleep(Duration::from_secs(5));
        tokio::pin!(stalled);
        let mut byte = [0u8; 1];
        loop {
            tokio::select! {
                biased;
                // EOF, malformed extra input, or loss of ownership cancels, never commits.
                _ = peer.read(&mut byte) => {
                    let _ = backend.cancel_dictation(Some(session)).await;
                    return json!({"ok": false, "cancelled": true, "error": "terminal client disconnected or cancelled"});
                }
                _ = &mut deadline => {
                    let _ = backend.cancel_dictation(Some(session)).await;
                    return json!({"ok": false, "cancelled": true, "error": "terminal capture exceeded its 30 minute safety limit"});
                }
                _ = &mut stalled => {
                    let _ = backend.cancel_dictation(Some(session)).await;
                    return json!({"ok": false, "cancelled": true, "error": "microphone audio stalled; this is not treated as silence"});
                }
                event = events.recv() => {
                    let event = match event {
                        Ok(event) => event,
                        Err(openless_core::EventRecvError::Lagged(_)) => {
                            let _ = backend.cancel_dictation(Some(session)).await;
                            return json!({"ok": false, "error": "terminal recording event stream lost ownership evidence"});
                        }
                        Err(openless_core::EventRecvError::Empty) => continue,
                        Err(_) => { let _ = backend.cancel_dictation(Some(session)).await; return json!({"ok": false, "error": "backend event stream closed"}); }
                    };
                    if event.session_id != Some(session) { continue; }
                    match event.kind {
                        openless_core::BackendEventKind::RecordingControlRequested(control) if control.session_id == session => {
                            match control.action {
                                openless_core::RecordingControlAction::Cancel => {
                                    let _ = backend.cancel_dictation(Some(session)).await;
                                    return json!({"ok": false, "cancelled": true, "error": "volume stayed below threshold for ten seconds"});
                                }
                                openless_core::RecordingControlAction::Stop => {
                                    // Freeze/check the owned generation before asking Core to stop.
                                    if backend.snapshot().dictation.session_id != Some(session) {
                                        return json!({"ok": false, "error": "recording ownership changed"});
                                    }
                                    return tokio::select! {
                                        result = backend.stop_dictation_session(session) => match result {
                                            Ok(result) => json!({"ok": true, "text": super::preferred_text(&result), "rawText": result.raw_text, "polishedText": result.polished_text}),
                                            Err(error) => json!({"ok": false, "error": error.to_string()}),
                                        },
                                        _ = peer.read(&mut byte) => {
                                            let _ = backend.cancel_dictation(Some(session)).await;
                                            json!({"ok": false, "cancelled": true, "error": "terminal client disconnected during processing"})
                                        },
                                        _ = &mut deadline => {
                                            let _ = backend.cancel_dictation(Some(session)).await;
                                            json!({"ok": false, "cancelled": true, "error": "terminal processing deadline exceeded"})
                                        }
                                    };
                                }
                            }
                        }
                        openless_core::BackendEventKind::DictationCompleted(result) => {
                            return json!({"ok": true, "text": super::preferred_text(&result), "rawText": result.raw_text, "polishedText": result.polished_text});
                        }
                        openless_core::BackendEventKind::DictationStateChanged(state) => {
                            if matches!(state.phase, openless_core::DictationPhase::Starting | openless_core::DictationPhase::Recording) {
                                if state.recording_ready { stalled.as_mut().reset(tokio::time::Instant::now() + Duration::from_secs(5)); }
                            } else if state.phase == openless_core::DictationPhase::Cancelled {
                                return json!({"ok": false, "cancelled": true, "error": "terminal recording cancelled"});
                            } else if state.phase == openless_core::DictationPhase::Failed {
                                let _ = backend.cancel_dictation(Some(session)).await;
                                return json!({"ok": false, "error": "terminal recording failed"});
                            } else {
                                // Manual stop may be transcribing. Wait for its result,
                                // not a microphone stream which Core has already closed.
                                stalled.as_mut().reset(tokio::time::Instant::now() + Duration::from_secs(30 * 60));
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    });
    let _ = stream.set_nonblocking(false);
    if request["cues"] != false {
        openless_linux_host::play_terminal_cue(if result["ok"] == true {
            openless_linux_host::TerminalCue::Complete
        } else if result["cancelled"] == true {
            openless_linux_host::TerminalCue::Cancel
        } else {
            openless_linux_host::TerminalCue::Error
        });
    }
    result
}
