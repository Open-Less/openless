use super::*;

#[tokio::test]
async fn server_end_before_stop_replays_only_the_uncovered_tail_at_a_pause() {
    let (endpoint, server) = serve(|mut socket| async move {
        ready(&mut socket).await;
        for _ in 0..6 {
            assert!(receive(&mut socket).await["realtimeInput"]["audio"].is_object());
        }
        send(
            &mut socket,
            json!({"serverContent": {
                "inputTranscription": {"text": "First."}, "generationComplete": true
            }}),
            true,
        )
        .await;
        for _ in 0..2 {
            send(
                &mut socket,
                json!({"voiceActivity": {
                    "type": "ACTIVITY_END", "audioOffset": "0.540s"
                }}),
                true,
            )
            .await;
        }
        assert_eq!(
            receive(&mut socket).await,
            json!({"realtimeInput": {"activityStart": {}}})
        );
        assert_eq!(receive_audio_until_end(&mut socket).await, vec![42; 1920]);
        send(
            &mut socket,
            json!({"serverContent": {
                "inputTranscription": {"text": "Second."}, "generationComplete": true
            }}),
            true,
        )
        .await;
        assert_closed(&mut socket).await;
    })
    .await;
    let (capture, mut published) = notifying_capture();
    let asr = connect(&endpoint, capture).await;
    let mut pcm = vec![0; 19_200];
    pcm[17_280..].fill(42);
    asr.consume_pcm_chunk(&pcm);
    wait_for_snapshots(&mut published, 1).await;
    tokio::time::sleep(PENDING_WINDOW).await;
    let result = timeout(TEST_TIMEOUT, asr.finish()).await.unwrap().unwrap();
    assert_eq!(result.text, "First. Second.");
    assert_eq!(result.duration_ms, 600);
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
