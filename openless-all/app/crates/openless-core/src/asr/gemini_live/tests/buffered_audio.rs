use super::*;
use crate::asr::gemini_live::TRANSCRIBE_LIVE_1_MODEL;

#[tokio::test(start_paused = true)]
async fn buffered_30_second_recording_can_be_fed_in_one_synchronous_call() {
    replay(&[30 * 32_000 + 102], false, false).await;
}

#[tokio::test(start_paused = true)]
async fn recording_at_the_limit_reserves_room_for_its_tail_and_finish_marker() {
    replay(
        &[180 * 32_000, 180 * 32_000, 180 * 32_000, 60 * 32_000 - 2],
        false,
        false,
    )
    .await;
}

#[tokio::test(start_paused = true)]
async fn smart_revises_only_the_current_connection_and_renews_before_expiry() {
    replay(&[150 * 32_000; 4], true, true).await;
}

#[tokio::test(start_paused = true)]
async fn both_models_split_before_the_observed_cutoff_and_across_the_archive_threshold() {
    for seconds in [239, 300, 301, 570] {
        let mut sizes = vec![150 * 32_000; seconds / 150];
        if seconds % 150 != 0 {
            sizes.push(seconds % 150 * 32_000);
        }
        replay(&sizes, true, seconds == 301).await;
    }
}

/// Step the virtual clock while keeping the loopback socket runnable. Tokio's
/// automatic jumps would skip directly to the setup timeout during real I/O.
async fn replay(sizes: &[usize], pauses: bool, smart: bool) {
    let driver = tokio::spawn(async {
        loop {
            tokio::time::advance(Duration::from_millis(5)).await;
            tokio::task::yield_now().await;
        }
    });
    let mut pcm = (0..sizes.iter().sum::<usize>())
        .map(|index| (index % 251) as u8)
        .collect::<Vec<_>>();
    if pauses {
        for chunk in pcm.as_chunks_mut::<{ 150 * 32_000 }>().0 {
            chunk[149 * 32_000..].fill(0);
        }
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut config = config(&format!("http://{}/v1beta", listener.local_addr().unwrap()));
    if smart {
        config.mode = TranscriptionMode::Smart;
        config.model = TRANSCRIBE_LIVE_1_MODEL.into();
    }
    let model = config.model.clone();
    let expected = pcm.clone();
    let turns = sizes.to_vec();
    let server = tokio::spawn(async move {
        let mut received = 0;
        let mut socket = None;
        let mut cumulative = Vec::new();
        let turns_per_socket = if pauses { 3 } else { 2 };
        for (index, size) in turns.into_iter().enumerate() {
            if index == turns_per_socket {
                assert_closed(socket.as_mut().unwrap()).await;
                socket = None;
                cumulative.clear();
            }
            if socket.is_none() {
                let (stream, _) = listener.accept().await.unwrap();
                stream.set_nodelay(true).unwrap();
                let mut next = tokio_tungstenite::accept_async(stream).await.unwrap();
                let setup = receive(&mut next).await;
                assert_eq!(setup["setup"]["model"], format!("models/{model}"));
                send(&mut next, json!({"setupComplete": {}}), true).await;
                socket = Some(next);
            }
            let current = socket.as_mut().unwrap();
            assert_eq!(
                receive(current).await,
                json!({"realtimeInput": {"activityStart": {}}})
            );
            let audio = receive_audio_until_end(current).await;
            assert_eq!(audio.len(), size, "activity {index}");
            assert!(
                audio == expected[received..received + size],
                "PCM changed or reordered"
            );
            received += size;
            cumulative.push("Repeat.");
            let final_text = if smart {
                cumulative.join(" ")
            } else {
                "Repeat.".to_owned()
            };
            send(
                current,
                json!({"serverContent": {
                    "inputTranscription": {"text": final_text}, "generationComplete": true
                }}),
                true,
            )
            .await;
        }
        assert_eq!(received, expected.len());
        assert_closed(socket.as_mut().unwrap()).await;
    });
    let started = tokio::time::Instant::now();
    let capture = Arc::new(TranscriptCapture::default());
    let asr = GeminiLiveASR::connect(config, capture, Arc::new(TokioTaskSpawner))
        .await
        .unwrap();
    asr.consume_pcm_chunk(&pcm);
    let transcript = timeout(Duration::from_secs(700), asr.finish())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(transcript.text, vec!["Repeat."; sizes.len()].join(" "));
    assert_eq!(transcript.duration_ms, (pcm.len() / 32) as u64);
    assert!(started.elapsed() >= Duration::from_millis(transcript.duration_ms));
    server.await.unwrap();
    driver.abort();
}

#[tokio::test(flavor = "current_thread")]
async fn recording_longer_than_ten_minutes_fails_without_sending_audio() {
    let (endpoint, server) = serve(|mut socket| async move {
        ready(&mut socket).await;
        assert_closed(&mut socket).await;
    })
    .await;
    let capture = Arc::new(TranscriptCapture::default());
    let asr = connect(&endpoint, capture.clone()).await;
    asr.consume_pcm_chunk(&vec![1; 32_000 * 600 + 2]);
    let error = timeout(TEST_TIMEOUT, asr.finish())
        .await
        .unwrap()
        .unwrap_err()
        .to_string();
    assert!(error.contains("10 minutes"));
    capture.assert_snapshots(&[]);
    server.await.unwrap();
}
