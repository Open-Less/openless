use openless_core::{BackendError, SelectionVoiceApi, SessionId};
use openless_desktop_host::qa::NativeSelection;

impl NativeSelection for crate::LinuxSelectionRuntime {
    fn capture(&self, session_id: SessionId) -> Option<String> {
        if crate::fcitx5::available() {
            if let Some(text) =
                crate::fcitx5::capture_selection_target(&session_id.to_string(), true)
                    .ok()
                    .filter(|text| !text.trim().is_empty())
            {
                return Some(text);
            }
        }
        #[cfg(target_os = "linux")]
        if let Ok(Some(text)) = crate::clipboard_fallback::read_primary_selection() {
            if !text.trim().is_empty() {
                return Some(text);
            }
        }
        None
    }

    fn transfer(
        &self,
        voice: &dyn SelectionVoiceApi,
        question: SessionId,
        target: SessionId,
        source: String,
    ) -> Result<(), BackendError> {
        self.transfer_qa_target(question, target, source)?;
        if let Err(error) = voice.attach_native_target(target) {
            self.release_target(target)?;
            return Err(error);
        }
        Ok(())
    }

    fn release(&self, question: SessionId) {
        let _ = crate::fcitx5::cancel_selection_target(&question.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::LinuxBackendSlot;
    use futures_util::future::BoxFuture;
    use openless_core::{
        AudioRecorder, BackendConfig, BackendDependencies, BackendErrorCode, DictationContext,
        OpenLessBackend, QaPhase, QaRuntimeAdapter, RecordingProgressSink,
    };
    use openless_desktop_host::qa::{DesktopQaRuntime, Targets};
    use std::sync::Arc;

    fn test_runtime(slot: LinuxBackendSlot) -> Arc<DesktopQaRuntime> {
        Arc::new(DesktopQaRuntime::new(
            move || slot.lock().unwrap().upgrade(),
            Arc::new(openless_core::UnsupportedCredentialStore),
            Targets::Native(Arc::new(crate::LinuxSelectionRuntime::new(
                Default::default(),
                #[cfg(target_os = "linux")]
                None,
                false,
            ))),
        ))
    }

    struct PendingRecorder {
        entered: Arc<tokio::sync::Semaphore>,
        gate: Arc<tokio::sync::Semaphore>,
        recorder: openless_core::testing::FixtureAudioRecorder,
        fatal: bool,
    }

    impl AudioRecorder for PendingRecorder {
        fn start(
            &self,
            session_id: SessionId,
            context: Arc<DictationContext>,
            consumer: Arc<dyn openless_core::AudioConsumer>,
            progress: Arc<dyn RecordingProgressSink>,
        ) -> BoxFuture<'static, Result<Box<dyn openless_core::ActiveRecording>, BackendError>>
        {
            let entered = self.entered.clone();
            let gate = self.gate.clone();
            let recorder = self.recorder.clone();
            let fatal = self.fatal;
            Box::pin(async move {
                entered.add_permits(1);
                gate.acquire().await.unwrap().forget();
                if fatal {
                    progress.publish(openless_core::RecordingEvent::Fatal(BackendError::new(
                        BackendErrorCode::Platform,
                        "fixture microphone disconnected",
                    )))?;
                }
                recorder
                    .start(session_id, context, consumer, progress)
                    .await
            })
        }
    }

    fn voice_backend(
        recorder: Arc<PendingRecorder>,
    ) -> (
        Arc<OpenLessBackend>,
        Arc<DesktopQaRuntime>,
        std::path::PathBuf,
    ) {
        let slot = LinuxBackendSlot::default();
        let runtime = test_runtime(slot.clone());
        let data_dir =
            std::env::temp_dir().join(format!("openless-linux-qa-lifecycle-{}", SessionId::new()));
        let mut dependencies = BackendDependencies::unsupported();
        dependencies.qa_runtime = Some(runtime.clone());
        dependencies.dictation_engine = Arc::new(openless_core::PipelineDictationEngine::new(
            recorder,
            Arc::new(
                openless_core::testing::FixtureTranscriptionEngine::successful("question", 100),
            ),
            Arc::new(openless_core::testing::FixtureTextPolisher::successful(
                "unused",
            )),
        ));
        crate::install_host_ports().unwrap();
        let backend = Arc::new(
            OpenLessBackend::new(
                BackendConfig {
                    data_dir: data_dir.clone(),
                    platform_profile: crate::default_linux_platform_profile(),
                    ..Default::default()
                },
                dependencies,
            )
            .unwrap(),
        );
        *slot.lock().unwrap() = Arc::downgrade(&backend);
        (backend, runtime, data_dir)
    }

    #[tokio::test]
    async fn cancelled_startup_closes_the_late_native_capture_once() {
        let recorder = Arc::new(PendingRecorder {
            entered: Arc::new(tokio::sync::Semaphore::new(0)),
            gate: Arc::new(tokio::sync::Semaphore::new(0)),
            recorder: openless_core::testing::FixtureAudioRecorder::default(),
            fatal: false,
        });
        let (backend, runtime, data_dir) = voice_backend(recorder.clone());
        let qa = backend.services().qa.clone();
        qa.set_edit_instruction_mode(true).await.unwrap();
        let starting = tokio::spawn(qa.toggle_recording());
        recorder.entered.acquire().await.unwrap().forget();
        let session_id = qa.snapshot().await.unwrap().session_id.unwrap();
        qa.cancel(Some(session_id)).await.unwrap();
        recorder.gate.add_permits(1);
        assert_eq!(
            starting.await.unwrap().unwrap_err().code,
            BackendErrorCode::Cancelled
        );
        assert_eq!(recorder.recorder.stop_count(), 1);
        assert!(runtime.active_sessions().is_empty());
        assert_eq!(qa.snapshot().await.unwrap().phase, QaPhase::Cancelled);
        drop(backend);
        let _ = std::fs::remove_dir_all(data_dir);
    }

    #[tokio::test]
    async fn startup_silence_and_fatal_events_are_armed_after_capture_installation() {
        for fatal in [false, true] {
            let recorder = Arc::new(PendingRecorder {
                entered: Arc::new(tokio::sync::Semaphore::new(0)),
                gate: Arc::new(tokio::sync::Semaphore::new(1)),
                recorder: openless_core::testing::FixtureAudioRecorder::new(
                    vec![],
                    if fatal { vec![] } else { vec![(10_000, 0.0)] },
                ),
                fatal,
            });
            let (backend, runtime, data_dir) = voice_backend(recorder.clone());
            let mut preferences = backend.get_preferences();
            preferences.silence_auto_stop_enabled = true;
            preferences.hotkey.mode = openless_core::shared_types::HotkeyMode::Toggle;
            backend
                .update_settings(
                    preferences,
                    openless_core::SettingsUpdateOptions::STRICT,
                    &openless_core::NoopSettingsRuntime,
                )
                .unwrap();
            let qa = &backend.services().qa;
            qa.set_edit_instruction_mode(true).await.unwrap();
            qa.toggle_recording().await.unwrap();
            tokio::time::timeout(std::time::Duration::from_secs(1), async {
                loop {
                    if qa.snapshot().await.unwrap().phase != QaPhase::Recording {
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("queued startup terminal must be dispatched");
            assert_eq!(
                qa.snapshot().await.unwrap().phase,
                if fatal {
                    QaPhase::Failed
                } else {
                    QaPhase::Cancelled
                }
            );
            assert_eq!(recorder.recorder.stop_count(), 1);
            assert!(runtime.active_sessions().is_empty());
            drop(backend);
            let _ = std::fs::remove_dir_all(data_dir);
        }
    }

    #[tokio::test]
    async fn cancelled_text_preparation_does_not_reinstall_host_context() {
        crate::install_host_ports().unwrap();
        struct PendingContext(Arc<tokio::sync::Semaphore>, Arc<tokio::sync::Semaphore>);
        impl openless_core::HostContextAdapter for PendingContext {
            fn capture(
                &self,
                _include_cursor: bool,
            ) -> BoxFuture<'static, Result<openless_core::HostContextCapture, BackendError>>
            {
                let entered = self.0.clone();
                let gate = self.1.clone();
                Box::pin(async move {
                    entered.add_permits(1);
                    gate.acquire().await.unwrap().forget();
                    Ok(openless_core::HostContextCapture::default())
                })
            }
        }
        let entered = Arc::new(tokio::sync::Semaphore::new(0));
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        let slot = LinuxBackendSlot::default();
        let runtime = test_runtime(slot.clone());
        let data_dir =
            std::env::temp_dir().join(format!("openless-linux-qa-context-{}", SessionId::new()));
        let mut dependencies = BackendDependencies::unsupported();
        dependencies.services.host_context =
            Arc::new(PendingContext(entered.clone(), gate.clone()));
        let backend = Arc::new(
            OpenLessBackend::new(
                BackendConfig {
                    data_dir: data_dir.clone(),
                    platform_profile: crate::default_linux_platform_profile(),
                    ..Default::default()
                },
                dependencies,
            )
            .unwrap(),
        );
        *slot.lock().unwrap() = Arc::downgrade(&backend);
        let session_id = SessionId::new();
        let mut preferences = backend.get_preferences();
        preferences.cursor_context_enabled = true;
        backend
            .update_settings(
                preferences,
                openless_core::SettingsUpdateOptions::STRICT,
                &openless_core::NoopSettingsRuntime,
            )
            .unwrap();
        let preparing = tokio::spawn(runtime.prepare_text(session_id, "question".into()));
        tokio::time::timeout(std::time::Duration::from_secs(5), entered.acquire())
            .await
            .expect("host context capture must begin")
            .unwrap()
            .forget();
        assert_eq!(runtime.active_sessions(), [session_id]);
        runtime.cancel(session_id).await.unwrap();
        gate.add_permits(1);
        assert_eq!(
            preparing.await.unwrap().unwrap_err().code,
            BackendErrorCode::Cancelled
        );
        assert!(runtime.active_sessions().is_empty());
        drop(backend);
        let _ = std::fs::remove_dir_all(data_dir);
    }
}
