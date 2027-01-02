use super::*;

fn signal(n: u64, v: f32) -> openless_values::AudioFrame {
    let mut f = frame(n);
    f.samples.fill(v);
    f
}
async fn standby(app: &App, target: StandbyState) {
    tokio::time::timeout(Duration::from_secs(2),async{
 loop{if matches!(app.view(SnapshotRequest::Standby).await,Projection::Standby(s) if s==target){return}tokio::task::yield_now().await;}
 }).await.expect("standby transition")
}
#[tokio::test]
async fn verified_wake_is_strictly_local_and_only_subsequent_audio_reaches_sinks() {
    let lab = Lab::new();
    {
        let mut p = lab.settings.lock().unwrap();
        p.settings.voice_activation = true;
        p.settings.capture.wake_phrase = Some("Start".into());
        p.settings.capture.finish_phrase = Some("Send".into());
        p.settings.capture.polish_skip_chars = 64;
        p.settings.desktop.debug_audio = true;
        p.settings.desktop.archive_raw = true;
        p.settings.desktop.archive_processed = true;
    }
    lab.wake_answers
        .lock()
        .unwrap()
        .extend([Ok(Some("not awake".into())), Ok(Some("Ｓｔａｒｔ".into()))]);
    lab.answers
        .lock()
        .unwrap()
        .push_back(Ok("Hello send!".into()));
    let app = lab.client().await;
    standby(&app, StandbyState::Listening).await;
    let cursor = app.cursor().await;
    lab.capture.send(Ok(signal(0, 0.125))).await;
    settle(|| lab.wake_input.lock().unwrap().len() == 1).await;
    assert!(matches!(
        app.view(SnapshotRequest::Dictation).await,
        Projection::Dictation(DictationState::Idle)
    ));
    lab.capture.send(Ok(signal(1, 0.25))).await;
    settle(|| lab.key_capture.load(SeqCst)).await;
    assert_eq!(
        *lab.wake_input.lock().unwrap(),
        vec![vec![4096; 1600], vec![8192; 1600]]
    );
    assert!(
        lab.provider_audio.lock().unwrap().is_empty()
            && lab.requests.lock().unwrap().is_empty()
            && lab.archives.lock().unwrap().is_empty()
    );
    assert!(
        lab.audio.lock().unwrap().is_empty()
            && lab.records.lock().unwrap().is_empty()
            && lab.syncing.lock().unwrap().is_empty()
    );
    assert!(
        lab.clipboard.lock().unwrap().is_empty()
            && lab.delivered.lock().unwrap().is_empty()
            && lab.observations.load(SeqCst) == 0
    );
    let Projection::Dictation(DictationState::Listening { session, .. }) =
        app.view(SnapshotRequest::Dictation).await
    else {
        panic!()
    };
    let until = app.cursor().await;
    let mut events = app.0.subscribe(cursor).await.unwrap();
    loop {
        let event = next(&mut events).await.unwrap().unwrap();
        assert!(!matches!(event.payload, EventPayload::Transcript(_)));
        if event.cursor == until {
            break;
        }
    }
    lab.capture.send(Ok(signal(0, 0.5))).await;
    app.done(Dictation(DictationCommand::Stop(session))).await;
    assert_eq!(*lab.provider_audio.lock().unwrap(), vec![vec![16384; 1600]]);
    assert_eq!(&*lab.delivered.lock().unwrap(), &["Hello"]);
    assert_eq!(lab.records.lock().unwrap().len(), 1);
    assert_eq!(lab.archives.lock().unwrap().len(), 2);
    assert!(
        lab.archives
            .lock()
            .unwrap()
            .iter()
            .all(|(_, f)| f.samples == vec![0.5; 1600])
    );
    assert_eq!(
        lab.audio.lock().unwrap().values().next().unwrap()[0].samples,
        vec![0.5; 1600]
    );
}
#[tokio::test]
async fn missing_or_failing_wake_model_never_falls_back_and_manual_capture_remains_available() {
    for missing in [false, true] {
        let lab = Lab::new();
        lab.settings.lock().unwrap().settings.voice_activation = true;
        lab.wake_missing.store(missing, SeqCst);
        lab.wake_answers
            .lock()
            .unwrap()
            .push_back(Err(LocalModelError::RuntimeUnavailable));
        let app = lab.client().await;
        if !missing {
            lab.capture.send(Ok(signal(0, 0.25))).await;
        }
        standby(
            &app,
            if missing {
                StandbyState::MissingModel
            } else {
                StandbyState::Failed
            },
        )
        .await;
        assert!(
            !lab.capture.active()
                && lab.requests.lock().unwrap().is_empty()
                && lab.archives.lock().unwrap().is_empty()
        );
        let id = app.start().await;
        lab.capture.send(Ok(signal(0, 0.5))).await;
        app.done(Dictation(DictationCommand::Stop(id))).await;
        assert_eq!(*lab.provider_audio.lock().unwrap(), vec![vec![16384; 1600]]);
    }
}

#[tokio::test]
async fn prewarming_reuses_only_the_last_half_second_and_stable_mode_connects_once_after_stop() {
    for (rate, channels) in [(16000, 1), (48000, 2)] {
        let lab = Lab::new();
        {
            let mut p = lab.settings.lock().unwrap();
            p.settings.capture.low_latency = true;
            p.settings.capture.stable_transcription = true;
            p.settings.capture.segment_seconds = Some(1);
            p.settings.capture.polish_skip_chars = 80;
        }
        if let ChannelTarget::Cloud(t) = &mut lab.channels.lock().unwrap().channels[0].target {
            t.service = ServiceId("volcengine".into())
        }
        let app = lab.client().await;
        standby(&app, StandbyState::Prewarmed).await;
        let sample = |n, v| {
            let mut f = signal(n, v);
            f.sample_rate = std::num::NonZeroU32::new(rate).unwrap();
            f.channels = std::num::NonZeroU16::new(channels).unwrap();
            f.samples = vec![v; (rate / 10) as usize * channels as usize];
            f
        };
        for i in 0..8 {
            lab.capture
                .send(Ok(sample(i, if i < 3 { 0.125 } else { 0.25 })))
                .await;
        }
        assert!(
            lab.provider_audio.lock().unwrap().is_empty()
                && lab.archives.lock().unwrap().is_empty()
                && lab.requests.lock().unwrap().is_empty()
        );
        let id = app.start().await;
        for i in 8..38 {
            lab.capture.send(Ok(sample(i, 0.5))).await;
        }
        assert!(
            lab.provider_audio.lock().unwrap().is_empty()
                && lab.requests.lock().unwrap().is_empty()
        );
        assert_eq!(lab.live_connections.load(SeqCst), 0);
        app.done(Dictation(DictationCommand::Stop(id))).await;
        assert_eq!(lab.live_connections.load(SeqCst), 0);
        assert_eq!(
            lab.provider_audio
                .lock()
                .unwrap()
                .iter()
                .map(Vec::len)
                .collect::<Vec<_>>(),
            vec![56000]
        );
        let samples = lab.provider_audio.lock().unwrap()[0].clone();
        assert!(samples[..8000].iter().all(|v| *v == 8192));
        assert!(samples[8000..].iter().all(|v| *v == 16384));
        let next_id = app.start().await;
        lab.capture.send(Ok(sample(0, 0.125))).await;
        app.done(Dictation(DictationCommand::Cancel(next_id))).await;
        assert_eq!(lab.provider_audio.lock().unwrap().len(), 1);
    }
}

#[tokio::test]
async fn live_rollovers_and_translation_finish_before_stop_with_exact_audio() {
    for translation in [false, true] {
        let lab = Lab::new();
        {
            let mut p = lab.settings.lock().unwrap();
            p.settings.capture.segment_seconds = Some(1);
            p.settings.capture.polish_skip_chars = 0;
        }
        if let ChannelTarget::Cloud(t) = &mut lab.channels.lock().unwrap().channels[0].target {
            t.service = ServiceId("volcengine".into())
        }
        lab.answers
            .lock()
            .unwrap()
            .extend(["First", "Second", "Third"].map(|s| Ok(s.to_string())));
        let app = lab.client().await;
        let id = app.start().await;
        if translation {
            app.done(Dictation(DictationCommand::Retarget {
                session: id,
                target: DictationTarget {
                    style: StyleTarget::Automatic,
                    translate_to: Some(LanguageTag("ja".into())),
                },
            }))
            .await;
        }
        let mut expected = vec![];
        for (n, sample) in [0.125, 0.25, 0.5].into_iter().enumerate() {
            let mut source = signal(n as u64, sample);
            source.samples = if translation {
                [vec![sample; 3200], vec![0.; 4800]].concat()
            } else {
                vec![sample; 16000]
            };
            expected.push(
                source
                    .samples
                    .iter()
                    .map(|v| (v * 32768.) as i16)
                    .collect::<Vec<_>>(),
            );
            lab.capture.send(Ok(source)).await;
            settle(|| lab.requests.lock().unwrap().len() > n).await;
        }
        assert!(lab.delivered.lock().unwrap().is_empty());
        app.done(Dictation(DictationCommand::Stop(id))).await;
        assert_eq!(*lab.provider_audio.lock().unwrap(), expected);
        assert_eq!(
            lab.delivered.lock().unwrap().as_slice(),
            &["First Second Third"]
        );
        assert_eq!(lab.requests.lock().unwrap().len(), 3);
        assert_eq!(lab.usage.lock().unwrap().len(), 3);
        assert_eq!(
            lab.records.lock().unwrap()[0].duration,
            Duration::from_millis(if translation { 1500 } else { 3000 })
        );
    }
}
#[tokio::test]
async fn shortcut_link_pauses_without_recording_and_disarms_slow_wake_on_revocation() {
    let lab = Lab::new();
    {
        let mut saved = lab.settings.lock().unwrap();
        saved.settings.voice_activation = true;
        saved.settings.capture.link_shortcut = true;
        saved.settings.capture.wake_phrase = Some("Begin".into());
        saved.settings.capture.shortcuts = vec![(
            HotkeyAction::Dictation,
            Shortcut {
                gesture: Gesture::Toggle,
                chord: vec![Key::Named("F8".into())],
            },
        )];
    }
    let app = lab.client().await;
    standby(&app, StandbyState::Paused).await;
    assert!(!lab.capture.active());
    let toggle = |at, pressed| {
        Ok(KeyEvent {
            key: Key::Named("F8".into()),
            pressed,
            at: MonotonicTick(at),
        })
    };
    for n in [0, 1, 2] {
        lab.keys.send(toggle(2 * n, true)).await;
        lab.keys.send(toggle(2 * n + 1, false)).await;
        standby(
            &app,
            if n == 1 {
                StandbyState::Paused
            } else {
                StandbyState::Listening
            },
        )
        .await;
        assert_eq!(lab.capture.active(), n != 1);
        assert!(!lab.key_capture.load(SeqCst));
    }
    lab.wake_answers
        .lock()
        .unwrap()
        .push_back(Ok(Some("begin".into())));
    lab.wake_delay.arm();
    lab.capture.send(Ok(signal(0, 0.25))).await;
    settle(|| lab.wake_delay.entered.load(SeqCst)).await;
    lab.granted.store(false, SeqCst);
    app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
        .await;
    settle(|| !lab.capture.active()).await;
    lab.wake_delay.resume.notify_one();
    lab.granted.store(true, SeqCst);
    app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
        .await;
    standby(&app, StandbyState::Paused).await;
    assert!(
        !lab.key_capture.load(SeqCst)
            && lab.requests.lock().unwrap().is_empty()
            && lab.provider_audio.lock().unwrap().is_empty()
    );
    lab.wake_missing.store(true, SeqCst);
    app.done(Dictation(DictationCommand::SetStandby(true)))
        .await;
    standby(&app, StandbyState::MissingModel).await;
    app.done(Providers(ProviderCommand::ChangeLocalModel(
        LocalModelChange::Install {
            model: LocalModelId(WAKE_MODEL_ID.into()),
            mirror: None,
        },
    )))
    .await;
    standby(&app, StandbyState::Listening).await;
    app.done(Dictation(DictationCommand::SetStandby(false)))
        .await;
    standby(&app, StandbyState::Paused).await;
    assert!(!lab.capture.active());
}

#[tokio::test]
async fn prewarm_pause_and_permission_loss_discard_old_frames_and_unrelated_enter_passes() {
    let lab = Lab::new();
    {
        let mut saved = lab.settings.lock().unwrap();
        saved.settings.capture.enter_to_finish = true;
        saved.settings.capture.low_latency = true;
        saved.settings.capture.shortcuts = vec![(
            HotkeyAction::Dictation,
            Shortcut {
                gesture: Gesture::Hold,
                chord: vec![Key::Named("F8".into())],
            },
        )];
    }
    let app = lab.client().await;
    standby(&app, StandbyState::Prewarmed).await;
    let finish = |at| {
        Ok(KeyEvent {
            key: Key::FinishRecording,
            pressed: true,
            at: MonotonicTick(at),
        })
    };
    let hold = |at, pressed| {
        Ok(KeyEvent {
            key: Key::Named("F8".into()),
            pressed,
            at: MonotonicTick(at),
        })
    };
    for revoke in [true, false] {
        lab.capture.send(Ok(signal(0, 0.25))).await;
        if revoke {
            lab.granted.store(false, SeqCst);
            app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
                .await;
            settle(|| !lab.capture.active()).await;
            lab.granted.store(true, SeqCst);
            app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
                .await;
        } else {
            app.done(Dictation(DictationCommand::SetStandby(false)))
                .await;
            assert!(!lab.capture.active());
            app.done(Dictation(DictationCommand::SetStandby(true)))
                .await;
        }
        standby(&app, StandbyState::Prewarmed).await;
        let id = app.start().await;
        assert!(!lab.enter.load(SeqCst));
        lab.keys.send(finish(10)).await;
        lab.capture.send(Ok(signal(0, 0.5))).await;
        app.done(Dictation(DictationCommand::Stop(id))).await;
        assert_eq!(
            lab.provider_audio.lock().unwrap().last().unwrap(),
            &vec![16384; 1600]
        );
        standby(&app, StandbyState::Prewarmed).await;
    }
    lab.keys.send(hold(20, true)).await;
    settle(|| lab.key_capture.load(SeqCst)).await;
    lab.capture.send(Ok(signal(0, 0.5))).await;
    lab.keys.send(finish(21)).await;
    assert!(lab.key_capture.load(SeqCst) && !lab.enter.load(SeqCst));
    lab.keys.send(hold(22, false)).await;
    settle(|| lab.records.lock().unwrap().len() == 3).await;
    app.done(Assist(AssistCommand::StartVoice(VoiceTask::Ask {
        conversation: None,
        attachments: vec![],
        allow_web_fallback: false,
    })))
    .await;
    let Projection::Assist(AssistState::Listening { session, .. }) =
        app.view(SnapshotRequest::Assist).await
    else {
        panic!()
    };
    lab.keys.send(finish(23)).await;
    assert!(lab.key_capture.load(SeqCst) && !lab.enter.load(SeqCst));
    app.done(Assist(AssistCommand::Cancel(session))).await;
    assert!(lab.records.lock().unwrap().len() == 3 && !lab.enter.load(SeqCst));
}

#[tokio::test]
async fn retained_audio_flows_in_bounded_chunks_and_is_never_published_after_cancel() {
    let lab = Lab::new();
    lab.settings
        .lock()
        .unwrap()
        .settings
        .capture
        .segment_seconds = Some(1);
    if let ChannelTarget::Cloud(t) = &mut lab.channels.lock().unwrap().channels[0].target {
        t.service = ServiceId("volcengine".into())
    }
    let app = lab.client().await;
    let id = app.start().await;
    let mut audio = signal(0, 0.25);
    audio.samples = vec![0.25; 16000];
    lab.capture.send(Ok(audio.clone())).await;
    settle(|| lab.recording_parts.load(SeqCst) == 10).await;
    assert!(lab.audio.lock().unwrap().is_empty());
    app.done(Dictation(DictationCommand::Cancel(id))).await;
    settle(|| lab.recording_aborts.load(SeqCst) == 1).await;
    assert!(lab.audio.lock().unwrap().is_empty() && lab.records.lock().unwrap().is_empty());
    let id = app.start().await;
    for n in 0..3 {
        audio.sequence = SequenceNo(n);
        audio.samples.fill((n + 1) as f32 / 8.);
        lab.capture.send(Ok(audio.clone())).await;
    }
    app.done(Dictation(DictationCommand::Stop(id))).await;
    let saved = lab.audio.lock().unwrap();
    assert_eq!(saved.len(), 1);
    let frames = saved.values().next().unwrap();
    assert_eq!(frames.len(), 30);
    for (n, frame) in frames.iter().enumerate() {
        assert_eq!(frame.sequence, SequenceNo(n as u64));
        assert_eq!(frame.samples, vec![(n / 10 + 1) as f32 / 8.; 1600]);
    }
}

#[tokio::test]
async fn a_stalled_recording_store_cannot_block_session_cancel_or_quit() {
    let lab = Lab::new();
    lab.settings
        .lock()
        .unwrap()
        .settings
        .capture
        .segment_seconds = Some(1);
    if let ChannelTarget::Cloud(t) = &mut lab.channels.lock().unwrap().channels[0].target {
        t.service = ServiceId("volcengine".into())
    }
    let app = lab.client().await;
    lab.recording_delay.arm();
    let id = app.start().await;
    for n in 0..5 {
        let mut audio = signal(n, 0.125);
        audio.samples = vec![0.125; 16000];
        lab.capture.send(Ok(audio)).await;
    }
    settle(|| lab.recording_delay.entered.load(SeqCst)).await;
    tokio::time::timeout(
        Duration::from_secs(2),
        app.done(Dictation(DictationCommand::Cancel(id))),
    )
    .await
    .unwrap();
    assert!(!lab.capture.active());
    let quit = app
        .accept(Lifecycle(LifecycleCommand::Dispatch(CliIntent::Quit)))
        .await
        .unwrap();
    let advance = async {
        loop {
            lab.time.send_modify(|t| *t += 1_000_000_000);
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(Duration::from_secs(2), async {
        tokio::select! {result=quit.result=>{result.unwrap();},_=advance=>unreachable!()}
    })
    .await
    .unwrap();
    assert!(lab.records.lock().unwrap().is_empty() && lab.audio.lock().unwrap().is_empty());
}

#[tokio::test]
async fn nonstable_live_prewarms_without_shortening_the_window_or_duplicates() {
    let lab = Lab::new();
    lab.settings.lock().unwrap().settings.capture.low_latency = true;
    if let ChannelTarget::Cloud(t) = &mut lab.channels.lock().unwrap().channels[0].target {
        t.service = ServiceId("volcengine".into())
    }
    let app = lab.client().await;
    standby(&app, StandbyState::Prewarmed).await;
    for n in 0..8 {
        lab.capture
            .send(Ok(signal(n, if n < 3 { 0.125 } else { 0.25 })))
            .await;
    }
    assert_eq!(lab.live_connections.load(SeqCst), 0);
    let id = app.start().await;
    for n in 8..48 {
        lab.capture.send(Ok(signal(n, 0.5))).await;
    }
    settle(|| lab.live_connections.load(SeqCst) > 0).await;
    assert!(lab.provider_audio.lock().unwrap().is_empty());
    app.done(Dictation(DictationCommand::Stop(id))).await;
    assert_eq!(lab.live_connections.load(SeqCst), 1);
    assert_eq!(
        *lab.provider_audio.lock().unwrap(),
        vec![[vec![8192; 8000], vec![16384; 64000]].concat()]
    );
    assert!(
        lab.audio
            .lock()
            .unwrap()
            .values()
            .all(|recording| recording.len() == 45)
    );
}

#[tokio::test]
async fn finish_phrase_in_its_own_window_keeps_the_previous_dictation() {
    let lab = Lab::new();
    {
        let mut p = lab.settings.lock().unwrap();
        p.settings.voice_activation = true;
        p.settings.capture.wake_phrase = Some("Begin".into());
        p.settings.capture.finish_phrase = Some("Finish".into());
        p.settings.capture.polish_skip_chars = 64;
        p.settings.capture.segment_seconds = Some(1);
    }
    lab.wake_answers
        .lock()
        .unwrap()
        .push_back(Ok(Some("Begin".into())));
    lab.answers
        .lock()
        .unwrap()
        .extend(["One phrase", "Finish"].map(|text| Ok(text.to_owned())));
    let app = lab.client().await;
    standby(&app, StandbyState::Listening).await;
    lab.capture.send(Ok(signal(0, 0.125))).await;
    settle(|| lab.key_capture.load(SeqCst)).await;
    let Projection::Dictation(DictationState::Listening { session, .. }) =
        app.view(SnapshotRequest::Dictation).await
    else {
        panic!()
    };
    let mut data = signal(0, 0.25);
    data.samples = vec![0.25; 19200];
    lab.capture.send(Ok(data)).await;
    app.done(Dictation(DictationCommand::Stop(session))).await;
    assert_eq!(&*lab.delivered.lock().unwrap(), &["One phrase"]);
    let records = lab.records.lock().unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].original_text, "One phrase");
    assert_eq!(records[0].final_text, "One phrase");
}
