use super::*;
use crate::testing::{FixtureDictationEngine, FixtureEngineAction};
use crate::{CaptureFeedback, StartCue};
use std::future::{pending, ready};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::timeout;

struct CompletionSignal(Arc<Notify>);

impl crate::config::TaskSpawner for CompletionSignal {
    fn spawn(&self, task: BoxFuture<'static, ()>) {
        let completed = self.0.clone();
        tokio::spawn(async move {
            task.await;
            completed.notify_one();
        });
    }
}

async fn assert_busy(backend: &OpenLessBackend, owner: SessionId) {
    let error = backend
        .start_terminal_dictation(Default::default(), true, ready(()))
        .await
        .expect_err("a rejected terminal cannot cancel the current owner");
    assert_eq!(error.code, BackendErrorCode::Busy);
    assert_eq!(backend.snapshot().dictation.session_id, Some(owner));
}

#[tokio::test]
async fn terminal_disconnect_cancels_start_but_holds_the_mic_until_native_release() {
    let (mut backend, _) = backend();
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let completed = Arc::new(Notify::new());
    backend.backend.deps.dictation_engine = Arc::new(BlockingStartEngine {
        entered: entered.clone(),
        release: release.clone(),
    });
    backend.backend.deps.task_spawner = Arc::new(CompletionSignal(completed.clone()));
    backend.start().await.unwrap();
    let mut events = backend.subscribe();
    let mut first = None;
    let disconnect = async {
        entered.notified().await;
        let state = backend.snapshot().dictation;
        assert_eq!(state.phase, DictationPhase::Starting);
        first = state.session_id;
        assert_busy(&backend, first.unwrap()).await;
    };
    let attempt = backend.start_terminal_dictation(Default::default(), true, disconnect);
    let error = timeout(Duration::from_secs(2), attempt)
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(error.code, BackendErrorCode::Cancelled);
    assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Idle);
    assert!(!backend.voice_sessions_idle_for_test());
    let busy = backend
        .start_terminal_dictation(Default::default(), false, pending())
        .await;
    assert_eq!(busy.unwrap_err().code, BackendErrorCode::Busy);

    release.notify_one();
    timeout(Duration::from_secs(2), async {
        while !backend.voice_sessions_idle_for_test() {
            completed.notified().await;
        }
    })
    .await
    .expect("a late driver must release its cancelled reservation");
    let mut cancelled = false;
    while let Ok(event) = events.try_recv() {
        if let BackendEventKind::DictationStateChanged(snapshot) = event.kind {
            if event.session_id == first {
                assert_ne!(snapshot.phase, DictationPhase::Recording);
                cancelled |= snapshot.phase == DictationPhase::Cancelled;
            }
        }
    }
    assert!(cancelled);
    release.notify_one();
    let next = backend
        .start_terminal_dictation(Default::default(), false, pending())
        .await
        .unwrap();
    assert_ne!(Some(next), first);
    assert_busy(&backend, next).await;
    backend.cancel_dictation(Some(next)).await.unwrap();
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn terminal_disconnect_before_native_start_releases_immediately() {
    struct BlockContextOnce(Mutex<Option<Arc<Notify>>>);
    impl HostContextAdapter for BlockContextOnce {
        fn capture(&self, _: bool) -> BoxFuture<'static, Result<HostContextCapture, BackendError>> {
            let entered = self.0.lock().unwrap().take();
            boxed(async move {
                if let Some(entered) = entered {
                    entered.notify_one();
                    pending::<()>().await;
                }
                Ok(HostContextCapture::default())
            })
        }
    }

    let (mut backend, _) = backend();
    let entered = Arc::new(Notify::new());
    let engine = FixtureDictationEngine::successful("raw", "polished");
    backend.backend.deps.services.host_context =
        Arc::new(BlockContextOnce(Mutex::new(Some(entered.clone()))));
    backend.backend.deps.dictation_engine = Arc::new(engine.clone());
    backend.start().await.unwrap();
    let attempt = backend.start_terminal_dictation(Default::default(), true, entered.notified());
    let error = timeout(Duration::from_secs(2), attempt)
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(error.code, BackendErrorCode::Cancelled);
    assert!(backend.voice_sessions_idle_for_test());
    assert!(engine.contexts().is_empty());
    let owner = backend.start_dictation().await.unwrap();
    assert_busy(&backend, owner).await;
    assert_eq!(
        engine.actions().last(),
        Some(&FixtureEngineAction::Start(owner))
    );
    backend.cancel_dictation(Some(owner)).await.unwrap();
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn terminal_feedback_is_scoped_to_a_microphone_session() {
    let (mut backend, _) = backend();
    let engine = FixtureDictationEngine::successful("raw", "polished");
    backend.backend.deps.dictation_engine = Arc::new(engine.clone());
    backend.start().await.unwrap();
    let mut prefs = backend.get_preferences();
    prefs.low_latency_dictation_enabled = true;
    prefs.mute_during_recording = true;
    prefs.audio_cue_on_record = true;
    backend.set_preferences(prefs).unwrap();
    for (audio_source, cues, cue, mute_output) in [
        (DictationAudioSource::Microphone, false, StartCue::Off, true),
        (
            DictationAudioSource::Microphone,
            true,
            StartCue::Required,
            true,
        ),
        (DictationAudioSource::External, true, StartCue::Off, false),
    ] {
        let options = DictationStartOptions {
            audio_source,
            insert_text: true,
            ..Default::default()
        };
        let id = backend
            .start_terminal_dictation(options, cues, pending())
            .await
            .unwrap();
        let context = engine.contexts().pop().unwrap();
        assert_eq!(
            context.recording.feedback,
            CaptureFeedback { cue, mute_output }
        );
        assert_eq!(context.recording.silence_after_ms, Some(15_000));
        assert!(!context.insertion.enabled);
        backend.cancel_dictation(Some(id)).await.unwrap();
    }
    let ordinary = backend.start_dictation().await.unwrap();
    let context = engine.contexts().pop().unwrap();
    assert_eq!(
        context.recording.feedback,
        CaptureFeedback::microphone(true, true)
    );
    assert_eq!(context.recording.silence_after_ms, None);
    backend.cancel_dictation(Some(ordinary)).await.unwrap();
    backend.shutdown().await.unwrap();
}
