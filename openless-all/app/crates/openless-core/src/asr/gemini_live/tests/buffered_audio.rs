use super::super::{
    activity::{Audio, Limits},
    CHUNK_BYTES, MAX_AUDIO_BYTES, TRANSCRIBE_LIVE_1_MODEL,
};
use super::*;

#[test]
fn production_limits_split_at_a_pause_or_bound_continuous_speech() {
    for (frames, pause) in [(1500, true), (1800, false)] {
        let mut audio = Audio::default();
        for index in 1..=frames {
            let frame = if pause && index > frames - 5 {
                &[0; CHUNK_BYTES]
            } else {
                &[42; CHUNK_BYTES]
            };
            assert_eq!(audio.push(frame, Limits::DEFAULT), index == frames);
        }
    }
    assert!(!Limits::DEFAULT.renew_after(Duration::from_secs(300)));
    assert!(Limits::DEFAULT.renew_after(Duration::from_secs(360)));
}

/// A synchronous archive feed must fit before the single-threaded worker runs.
#[tokio::test]
async fn ten_minutes_fit_the_queue_including_a_partial_last_frame() {
    for missing in [0, 2] {
        let (endpoint, server) = serve(|mut socket| async move {
            ready(&mut socket).await;
            assert_closed(&mut socket).await;
        })
        .await;
        let asr = connect(&endpoint, Arc::new(TranscriptCapture::default())).await;
        asr.consume_pcm_chunk(&vec![1; MAX_AUDIO_BYTES - missing]);
        assert!(asr.shutdown.borrow().is_none());
        {
            let audio = asr.audio.lock();
            assert_eq!(audio.bytes, MAX_AUDIO_BYTES - missing);
            assert_eq!(
                audio.sender.as_ref().unwrap().capacity(),
                usize::from(missing != 0)
            );
        }
        asr.cancel();
        server.await.unwrap();
    }
}

#[tokio::test]
async fn buffered_turns_preserve_repeats_room_tone_and_original_duration() {
    for smart in [true, false] {
        let model = if smart {
            TRANSCRIBE_LIVE_1_MODEL
        } else {
            MODEL
        };
        let room = 20i16.to_le_bytes().repeat(1600);
        let mut turn = vec![42; CHUNK_BYTES];
        turn.extend(room.repeat(5));
        let pcm = [turn.clone(), turn.clone(), room.clone()].concat();
        let (endpoint, server) = serve(move |mut socket| async move {
            let setup = receive(&mut socket).await;
            assert_eq!(setup["setup"]["model"], format!("models/{model}"));
            send(&mut socket, json!({"setupComplete":{}}), true).await;
            for expected in ["First.", if smart { "Revised. Revised." } else { "First." }] {
                assert_eq!(
                    receive(&mut socket).await,
                    json!({"realtimeInput":{"activityStart":{}}})
                );
                assert_eq!(receive_audio_until_end(&mut socket).await, turn);
                send(
                    &mut socket,
                    json!({"serverContent":{
                        "inputTranscription":{"text":expected},"generationComplete":true
                    }}),
                    true,
                )
                .await;
            }
            assert_eq!(
                receive(&mut socket).await,
                json!({"realtimeInput":{"activityStart":{}}})
            );
            assert_eq!(receive_audio_until_end(&mut socket).await, room);
            send(
                &mut socket,
                json!({"voiceActivity":{"type":"ACTIVITY_END","audioOffset":"1.300s"}}),
                true,
            )
            .await;
            assert_closed(&mut socket).await;
        })
        .await;
        let mut cfg = config(&endpoint);
        cfg.model = model.into();
        if smart {
            cfg.mode = TranscriptionMode::Smart;
        }
        let capture = Arc::new(TranscriptCapture::default());
        let asr = GeminiLiveASR::connect_with_limits(
            cfg,
            capture.clone(),
            Arc::new(TokioTaskSpawner),
            Limits {
                target: Duration::from_millis(600),
                ..Limits::DEFAULT
            },
        )
        .await
        .unwrap();
        let started = tokio::time::Instant::now();
        asr.consume_pcm_chunk(&pcm);
        let result = timeout(TEST_TIMEOUT, asr.finish()).await.unwrap().unwrap();
        assert!(started.elapsed() >= Duration::from_millis(1300));
        assert_eq!(result.duration_ms, 1300);
        let expected = if smart {
            "Revised. Revised."
        } else {
            "First. First."
        };
        assert_eq!(result.text, expected);
        capture.assert_snapshots(&["First.", expected]);
        server.await.unwrap();
    }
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
