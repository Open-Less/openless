mod common;
use common::*;

fn key(e: &mut Engine, k: Key, pressed: bool, ms: u64) {
    e.key(KeyEvent {
        key: k,
        pressed,
        at: MonotonicTick(ms * 1_000_000),
    })
    .unwrap();
}

#[test]
fn exact_chord_ignores_repeats_stale_events_and_escape_cancels_pending_work() {
    let left = Key::Control(Side::Left);
    let right = Key::Control(Side::Right);
    let space = Key::Named("Space".into());
    let mut e = Engine::new(Settings {
        shortcut: Some(Shortcut {
            chord: vec![left.clone(), space.clone()],
            gesture: Gesture::Hold,
        }),
        ..Settings::default()
    })
    .unwrap();
    key(&mut e, right.clone(), true, 1);
    key(&mut e, space.clone(), true, 2);
    assert_eq!(e.state(), &DictationState::Idle);
    key(&mut e, right, false, 3);
    key(&mut e, left, true, 4);
    assert_eq!(e.input_session(), Some(ID));
    key(&mut e, space.clone(), true, 5);
    key(&mut e, space.clone(), false, 2);
    e.audio(ID, frame(0, vec![0.2; 1600])).unwrap();
    assert!(matches!(
        e.state(),
        DictationState::Listening {
            level_per_mille: 800,
            ..
        }
    ));
    key(&mut e, space.clone(), false, 8);
    key(&mut e, space, false, 9);
    assert!(matches!(
        e.state(),
        DictationState::Processing { session: ID, .. }
    ));
    let job = next(&mut e);
    key(&mut e, Key::Escape, true, 10);
    assert_eq!(e.end(), Some(End::Cancelled));
    assert_eq!(e.complete(ID, job.sequence, Ok(())), Err(Error::Stale));
    assert_eq!(e.command(DictationCommand::Stop(ID)), Err(Error::Stale));
}

#[test]
fn toggle_and_double_tap_require_distinct_edges_and_honor_the_tap_window() {
    let k = Key::Meta(Side::Right);
    for gesture in [Gesture::Toggle, Gesture::DoubleTap] {
        let mut e = Engine::new(Settings {
            shortcut: Some(Shortcut {
                chord: vec![k.clone()],
                gesture,
            }),
            ..Settings::default()
        })
        .unwrap();
        let tap = |e: &mut Engine, ms| {
            key(e, k.clone(), true, ms);
            key(e, k.clone(), true, ms + 1);
            key(e, k.clone(), false, ms + 20);
        };
        if gesture == Gesture::DoubleTap {
            tap(&mut e, 1);
            tap(&mut e, 600);
            assert_eq!(e.state(), &DictationState::Idle);
        }
        tap(&mut e, 701);
        assert_eq!(e.input_session(), Some(ID));
        e.audio(ID, frame(0, vec![0.25; 1600])).unwrap();
        tap(&mut e, 1300);
        if gesture == Gesture::DoubleTap {
            assert_eq!(e.input_session(), Some(ID));
            tap(&mut e, 1450);
        }
        assert!(matches!(e.state(), DictationState::Processing { .. }));
    }
}

#[test]
fn shift_translation_ignores_combos_and_retargets_current_session_only() {
    let mut e = start(Settings {
        quick_translate: Some((LanguageTag("fr".into()), 2)),
        ..Settings::default()
    });
    let shift = Key::Shift(Side::Right);
    let x = Key::Named("x".into());
    key(&mut e, shift.clone(), true, 0);
    key(&mut e, x.clone(), true, 1);
    key(&mut e, x, false, 3);
    key(&mut e, shift.clone(), false, 5);
    for time in [30, 180] {
        key(&mut e, shift.clone(), true, time);
        key(&mut e, shift.clone(), false, time + 12);
        let DictationState::Listening { target, .. } = e.state() else {
            panic!("recording lost")
        };
        assert_eq!(target.translate_to.is_some(), time == 180);
    }
    e.audio(ID, frame(0, vec![0.25; 1600])).unwrap();
    assert_eq!(
        e.command(DictationCommand::Cancel(SessionId(0))),
        Err(Error::Stale)
    );
    e.command(DictationCommand::Stop(ID)).unwrap();
    assert!(
        matches!(e.state(),DictationState::Processing{target:DictationTarget{translate_to:Some(LanguageTag(s)),..},..} if s=="fr")
    );
}

fn pcm(job: Request) -> NormalizedPcm {
    let ProviderWork::Recognize(RecognitionRequest {
        audio: RecognitionAudio::Complete(data),
        ..
    }) = job.work
    else {
        panic!("expected normalized audio")
    };
    data
}

#[test]
fn voice_activation_retains_onset_then_silence_stops_or_cancels_without_speech() {
    let mut e = Engine::new(Settings {
        silence_ms: Some(40),
        ..Settings::default()
    })
    .unwrap();
    e.command(DictationCommand::SetVoiceActivation(true))
        .unwrap();
    assert!(e.input_session().is_none());
    assert!(!e.wake("start", "unrelated").unwrap());
    assert!(e.audio(ID, frame(0, vec![0.2; 1600])).is_err());
    assert_eq!(e.state(), &DictationState::Idle);
    assert!(e.wake("start", "ＳＴＡＲＴ!").unwrap());
    assert_eq!(e.input_session(), Some(ID));
    e.audio(ID, frame(1, vec![0.15; 480])).unwrap();
    assert!(matches!(e.state(), DictationState::Listening { .. }));
    e.audio(ID, frame(2, vec![0.; 640])).unwrap();
    assert!(matches!(e.state(), DictationState::Processing { .. }));
    let data = pcm(next(&mut e));
    assert_eq!(data.0.iter().filter(|&&v| v != 0).count(), 480);
    let mut quiet = start(Settings {
        silence_ms: Some(200),
        ..Settings::default()
    });
    quiet.audio(ID, frame(0, vec![0.; 160000])).unwrap();
    assert_eq!(quiet.end(), Some(End::Cancelled));
}

#[test]
fn normalization_wav_and_resampling_preserve_interleaving_duration_and_signed_samples() {
    let mut e = start(Settings::default());
    let mut input = frame(0, vec![-1., -1., 1., 1., 0.5, -0.5]);
    input.channels = 2.try_into().unwrap();
    e.audio(ID, input).unwrap();
    e.command(DictationCommand::Stop(ID)).unwrap();
    let data = pcm(next(&mut e));
    assert_eq!(data.0, [-32768, 32767, 0]);
    let bytes = wav(&data).unwrap();
    assert_eq!(&bytes[..12], b"RIFF\x2a\x00\x00\x00WAVE");
    assert_eq!(
        &bytes[20..36],
        &[1, 0, 1, 0, 128, 62, 0, 0, 0, 125, 0, 0, 2, 0, 16, 0]
    );
    assert_eq!(
        &bytes[36..],
        b"data\x06\x00\x00\x00\x00\x80\xff\x7f\x00\x00"
    );
    let mut e = start(Settings::default());
    for i in 0..441 {
        let mut input = frame(i, vec![0.1; 100]);
        input.sample_rate = 44100.try_into().unwrap();
        e.audio(ID, input).unwrap();
    }
    e.command(DictationCommand::Stop(ID)).unwrap();
    let pcm = pcm(next(&mut e));
    assert_eq!(pcm.0.len(), 16000);
    assert!(pcm.0[40..].iter().all(|&v| (v - 3277).abs() <= 1));
}

#[test]
fn echo_reference_is_time_aligned_and_noise_gate_does_not_mute_speech() {
    let mut e = start(Settings {
        echo_cancellation: true,
        noise_reduction: true,
        ..Settings::default()
    });
    let tone: Vec<f32> = (0..1600)
        .map(|i| if i % 2 == 0 { 0.2 } else { -0.2 })
        .collect();
    e.reference(ID, frame(0, tone.clone())).unwrap();
    e.audio(ID, frame(0, tone)).unwrap();
    e.audio(
        ID,
        AudioFrame {
            timestamp: MonotonicTick(100_000_000),
            ..frame(1, vec![0.001; 160])
        },
    )
    .unwrap();
    e.audio(
        ID,
        AudioFrame {
            timestamp: MonotonicTick(110_000_000),
            ..frame(2, vec![0.25; 160])
        },
    )
    .unwrap();
    e.command(DictationCommand::Stop(ID)).unwrap();
    let data = pcm(next(&mut e));
    assert!(data.0[800..1760].iter().all(|v| v.abs() < 50));
    assert!(data.0[1760..].iter().all(|v| *v > 8000));
}

#[test]
fn reject_invalid_configuration_and_discontinuous_or_nonfinite_input() {
    assert!(matches!(
        Engine::new(Settings {
            segment_seconds: Some(0),
            ..Settings::default()
        }),
        Err(Error::InvalidSettings)
    ));
    for invalid in [
        frame(0, vec![f32::NAN]),
        AudioFrame {
            discontinuity: true,
            ..frame(1, vec![0.1])
        },
        AudioFrame {
            channels: 2.try_into().unwrap(),
            ..frame(0, vec![0.1])
        },
    ] {
        let mut e = start(Settings::default());
        assert!(matches!(e.audio(ID, invalid), Err(Error::Audio(_))));
        assert!(matches!(e.end(), Some(End::Failed(Error::Audio(_)))));
    }
}

#[test]
fn missing_microphone_frame_fails_the_recording_and_preserves_completed_words() {
    let mut e = start(Settings {
        segment_seconds: Some(1),
        ..Settings::default()
    });
    e.audio(ID, frame(7, vec![0.2; 32000])).unwrap();
    let chunk = next(&mut e);
    reply(&mut e, &chunk, "first phrase");
    e.audio(ID, frame(8, vec![0.1; 160])).unwrap();
    let result = e.audio(ID, frame(10, vec![0.1; 160]));
    assert_eq!(result, Err(Error::Audio(AudioError::Interrupted)));
    assert_eq!(
        e.end(),
        Some(End::Failed(Error::Audio(AudioError::Interrupted)))
    );
    assert_eq!(e.remaining(), "first phrase");
    assert!(e.command(DictationCommand::Stop(ID)).is_err());
}
