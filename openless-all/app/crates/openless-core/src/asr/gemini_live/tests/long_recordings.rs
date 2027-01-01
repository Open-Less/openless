use super::super::activity::Limits;
use super::*;

#[tokio::test]
async fn smart_cut_racing_stop_retries_only_the_affected_activity_on_a_fresh_socket() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/v1beta", listener.local_addr().unwrap());
    let mut first = vec![42; 3200];
    first.extend(vec![0; 16000]);
    let mut second = vec![0; 17280];
    second.extend(vec![42; 1920]);
    let pcm = [first.clone(), second.clone()].concat();
    let server = tokio::spawn(async move {
        let mut socket = accept(&listener).await;
        assert_eq!(receive_audio_until_end(&mut socket).await, first);
        final_frame(&mut socket, "First.").await;
        assert_eq!(
            receive(&mut socket).await,
            json!({"realtimeInput": {"activityStart": {}}})
        );
        assert_eq!(receive_audio_until_end(&mut socket).await, second);
        final_frame(&mut socket, "First. Cut.").await;
        for _ in 0..2 {
            send(
                &mut socket,
                json!({"voiceActivity": {
                    "type": "ACTIVITY_END", "audioOffset": "1.140s"
                }}),
                true,
            )
            .await;
        }
        assert_closed(&mut socket).await;
        let mut retry = accept(&listener).await;
        assert_eq!(receive_audio_until_end(&mut retry).await, second);
        final_frame(&mut retry, "Second.").await;
        assert_closed(&mut retry).await;
    });
    let mut smart = config(&endpoint);
    smart.mode = TranscriptionMode::Smart;
    let capture = Arc::new(TranscriptCapture::default());
    let asr = GeminiLiveASR::connect_with_limits(
        smart,
        capture.clone(),
        Arc::new(TokioTaskSpawner),
        Limits {
            target: Duration::from_millis(600),
            ..Limits::DEFAULT
        },
    )
    .await
    .unwrap();
    asr.consume_pcm_chunk(&pcm);
    let result = timeout(TEST_TIMEOUT, asr.finish()).await.unwrap().unwrap();
    assert_eq!(result.text, "First. Second.");
    assert_eq!(result.duration_ms, 1200);
    capture.assert_snapshots(&["First.", "First. Cut.", "First. Second."]);
    server.await.unwrap();
}

async fn accept(listener: &TcpListener) -> ServerSocket {
    let (stream, _) = timeout(TEST_TIMEOUT, listener.accept())
        .await
        .unwrap()
        .unwrap();
    let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
    ready(&mut socket).await;
    socket
}

async fn final_frame(socket: &mut ServerSocket, text: &str) {
    send(
        socket,
        json!({"serverContent": {
            "inputTranscription": {"text": text}, "generationComplete": true
        }}),
        true,
    )
    .await;
}

#[tokio::test]
async fn unsafe_end_retries_the_activity_once_and_replaces_the_cut_text_atomically() {
    for (offset, replacement) in [
        (Some("0.040s"), "Recovered."),
        (None, "Recovered."),
        (None, ""),
        (Some("8s"), "Still truncated."),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/v1beta", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let mut socket = accept(&listener).await;
            assert!(receive(&mut socket).await["realtimeInput"]["audio"].is_object());
            send(
                &mut socket,
                json!({"voiceActivity": {
                    "type":"ACTIVITY_END", "audioOffset":offset
                }}),
                false,
            )
            .await;
            final_frame(&mut socket, "Truncated.").await;
            assert_closed(&mut socket).await;
            let mut retry = accept(&listener).await;
            assert_eq!(receive_audio_until_end(&mut retry).await, vec![42; 3200]);
            if replacement == "Still truncated." {
                send(
                    &mut retry,
                    json!({"voiceActivity": {
                        "type":"ACTIVITY_END", "audioOffset":"0.040s"
                    }}),
                    false,
                )
                .await;
            }
            final_frame(&mut retry, replacement).await;
            assert_closed(&mut retry).await;
            assert!(timeout(PENDING_WINDOW, listener.accept()).await.is_err());
        });
        let (capture, mut published) = notifying_capture();
        let asr = connect(&endpoint, capture.clone()).await;
        asr.consume_pcm_chunk(&[42; 3200]);
        wait_for_snapshots(&mut published, 1).await;
        let result = timeout(TEST_TIMEOUT, asr.finish()).await.unwrap();
        if replacement == "Recovered." {
            let result = result.unwrap();
            assert_eq!(result.text, "Recovered.");
            assert_eq!(result.duration_ms, 100);
            capture
                .snapshots
                .assert_snapshots(&["Truncated.", "Recovered."]);
        } else {
            assert!(result.is_err());
            assert_eq!(asr.confirmed_text(), "Truncated.");
            capture.snapshots.assert_snapshots(&["Truncated."]);
        }
        server.await.unwrap();
    }
}

#[tokio::test]
async fn go_away_drains_once_and_preserves_smart_prefix_across_connections() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/v1beta", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let mut first = accept(&listener).await;
        assert!(receive(&mut first).await["realtimeInput"]["audio"].is_object());
        send(&mut first, json!({"goAway":{"timeLeft":"50s"}}), true).await;
        assert!(receive_audio_until_end(&mut first).await.is_empty());
        final_frame(&mut first, "你好。").await;
        first.send(policy_close()).await.unwrap();
        assert_closed(&mut first).await;
        let mut second = accept(&listener).await;
        assert_eq!(receive_audio_until_end(&mut second).await, vec![16; 3500]);
        final_frame(&mut second, "你好。").await;
        assert_closed(&mut second).await;
    });
    let (capture, mut published) = notifying_capture();
    let mut smart = config(&endpoint);
    smart.mode = TranscriptionMode::Smart;
    let asr = GeminiLiveASR::connect(smart, capture.clone(), Arc::new(TokioTaskSpawner))
        .await
        .unwrap();
    asr.consume_pcm_chunk(&[42; 3200]);
    wait_for_snapshots(&mut published, 1).await;
    asr.consume_pcm_chunk(&[16; 3500]);
    let result = timeout(TEST_TIMEOUT, asr.finish()).await.unwrap().unwrap();
    assert_eq!(result.text, "你好。你好。");
    assert_eq!(result.duration_ms, 209);
    capture
        .snapshots
        .assert_snapshots(&["你好。", "你好。你好。"]);
    server.await.unwrap();
}

fn policy_close() -> Message {
    use tokio_tungstenite::tungstenite::protocol::{frame::coding::CloseCode, CloseFrame};
    Message::Close(Some(CloseFrame {
        code: CloseCode::Policy,
        reason: "aborted".into(),
    }))
}

#[tokio::test]
async fn expiry_without_a_final_replays_once_and_setup_remains_cancellable() {
    for cancel in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/v1beta", listener.local_addr().unwrap());
        let (started, reconnect) = oneshot::channel();
        let server = tokio::spawn(async move {
            let mut first = accept(&listener).await;
            assert!(receive(&mut first).await["realtimeInput"]["audio"].is_object());
            if cancel {
                send(&mut first, json!({"goAway":{}}), true).await;
            } else {
                send(&mut first, json!({"goAway":{"timeLeft":"1s"}}), true).await;
                assert!(receive_audio_until_end(&mut first).await.is_empty());
                first.send(policy_close()).await.unwrap();
            }
            assert_closed(&mut first).await;
            let (stream, _) = listener.accept().await.unwrap();
            let mut retry = tokio_tungstenite::accept_async(stream).await.unwrap();
            assert!(receive(&mut retry).await["setup"].is_object());
            started.send(()).unwrap();
            if !cancel {
                send(&mut retry, json!({"setupComplete":{}}), true).await;
                assert_eq!(
                    receive(&mut retry).await,
                    json!({"realtimeInput":{"activityStart":{}}})
                );
                assert_eq!(receive_audio_until_end(&mut retry).await, vec![42; 3200]);
                final_frame(&mut retry, "Complete.").await;
            }
            assert_closed(&mut retry).await;
        });
        let asr = connect(&endpoint, Arc::new(TranscriptCapture::default())).await;
        asr.consume_pcm_chunk(&[42; 3200]);
        timeout(TEST_TIMEOUT, reconnect).await.unwrap().unwrap();
        if cancel {
            asr.cancel();
        }
        let result = timeout(TEST_TIMEOUT, asr.finish()).await.unwrap();
        if cancel {
            assert!(result.unwrap_err().to_string().contains("cancelled"));
        } else {
            assert_eq!(result.unwrap().text, "Complete.");
        }
        timeout(TEST_TIMEOUT, server).await.unwrap().unwrap();
    }
}

#[tokio::test]
async fn stale_completion_cannot_finish_later_audio_on_metadata() {
    let (endpoint, server) = serve(|mut socket| async move {
        ready(&mut socket).await;
        assert!(receive(&mut socket).await["realtimeInput"]["audio"].is_object());
        final_frame(&mut socket, "First.").await;
        assert_eq!(receive_audio_until_end(&mut socket).await, vec![42; 3200]);
        send(
            &mut socket,
            json!({"usageMetadata": {"totalTokenCount": 2}}),
            true,
        )
        .await;
        tokio::time::sleep(Duration::from_millis(700)).await;
        final_frame(&mut socket, "Second.").await;
        assert_closed(&mut socket).await;
    })
    .await;
    let (capture, mut published) = notifying_capture();
    let asr = connect(&endpoint, capture).await;
    asr.consume_pcm_chunk(&[42; 3200]);
    wait_for_snapshots(&mut published, 1).await;
    asr.consume_pcm_chunk(&[42; 3200]);
    let result = timeout(TEST_TIMEOUT, asr.finish()).await.unwrap().unwrap();
    assert_eq!(result.text, "First. Second.");
    server.await.unwrap();
}

#[tokio::test]
async fn room_tone_without_a_final_can_finish_after_activity_end() {
    let (endpoint, server) = serve(|mut socket| async move {
        ready(&mut socket).await;
        receive_audio_until_end(&mut socket).await;
        send(
            &mut socket,
            json!({"voiceActivity": {"type":"ACTIVITY_END"}}),
            true,
        )
        .await;
        assert_closed(&mut socket).await;
    })
    .await;
    let asr = connect(&endpoint, Arc::new(TranscriptCapture::default())).await;
    asr.consume_pcm_chunk(&20i16.to_le_bytes().repeat(1600));
    let result = timeout(Duration::from_secs(2), asr.finish())
        .await
        .unwrap()
        .unwrap();
    assert!(result.text.is_empty());
    server.await.unwrap();
}
