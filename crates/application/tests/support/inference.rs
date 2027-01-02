use super::*;
impl ProviderTransport for Lab {
    fn seal_account(&self, key: CredentialRef) -> BoxFuture<'_, Result<(), ProviderError>> {
        let mut staged = self.staged_grants.lock().unwrap();
        let Some(at) = staged.iter().position(|item| item == &key) else {
            return answer(Err(ProviderError::Authentication));
        };
        self.saved_grants
            .lock()
            .unwrap()
            .push(staged.swap_remove(at));
        answer(Ok(()))
    }
    fn account(
        &self,
        channel: ChannelId,
        action: AccountAction,
    ) -> BoxFuture<'_, Result<AccountResult, ProviderError>> {
        let signed_in = |credential| AccountResult::SignedIn {
            credential,
            email: "user@synthetic.invalid".into(),
            models: vec![ProviderModel {
                id: ProviderModelId("chat".into()),
                name: "Chat".into(),
                roles: vec![ProviderRole::LanguageModel],
            }],
        };
        answer(Ok(match action {
            AccountAction::Begin | AccountAction::BeginSaved(_) => {
                *self.provider_pending.lock().unwrap() = Some(channel);
                AccountResult::Browser(format!("https://synthetic.invalid/{}", channel.0))
            }
            AccountAction::Finish => {
                if self.provider_pending.lock().unwrap().take() != Some(channel) {
                    return answer(Err(ProviderError::Authentication));
                }
                if self.paused.load(SeqCst) {
                    self.authorizing.store(true, SeqCst);
                    return Box::pin(std::future::pending());
                }
                let reference = CredentialRef::provider_generation(
                    channel,
                    Generation(self.epoch.fetch_add(1, SeqCst)),
                );
                self.staged_grants.lock().unwrap().push(reference.clone());
                signed_in(reference)
            }
            AccountAction::InspectSaved(key)
                if key.account_channel() == Some(channel)
                    && self.saved_grants.lock().unwrap().contains(&key) =>
            {
                signed_in(key)
            }
            AccountAction::InspectSaved(_) | AccountAction::Inspect => {
                AccountResult::SignedOut { revoked: false }
            }
            AccountAction::SignOutSaved(key) => {
                let mut saved = self.saved_grants.lock().unwrap();
                let before = saved.len();
                saved.retain(|item| item != &key);
                AccountResult::SignedOut {
                    revoked: before != saved.len(),
                }
            }
            AccountAction::SignOut => AccountResult::SignedOut { revoked: false },
            AccountAction::Discard(key) => {
                self.staged_grants
                    .lock()
                    .unwrap()
                    .retain(|item| item != &key);
                self.saved_grants
                    .lock()
                    .unwrap()
                    .retain(|item| item != &key);
                AccountResult::SignedOut { revoked: false }
            }
        }))
    }
    fn probe(&self, c: ProviderConnection) -> BoxFuture<'_, Result<(), ProviderError>> {
        self.probes.lock().unwrap().push(c.channel.service.0);
        Box::pin(async move {
            self.probe_delay.wait().await;
            Ok(())
        })
    }
    fn list_models(
        &self,
        c: ProviderConnection,
    ) -> BoxFuture<'_, Result<Vec<ProviderModel>, ProviderError>> {
        answer(Ok(vec![ProviderModel {
            id: ProviderModelId("recommended".into()),
            name: "Cloud".into(),
            roles: vec![c.role],
        }]))
    }
    fn start(
        &self,
        r: ProviderRequest,
    ) -> BoxFuture<
        '_,
        Result<BoxStream<'static, Result<ProviderEvent, ProviderError>>, ProviderError>,
    > {
        if self.prepare_delay.blocked.load(SeqCst) {
            return Box::pin(async move {
                self.prepare_delay.wait().await;
                self.start(r).await
            });
        }
        if matches!(r.work, ProviderWork::Generate { .. }) {
            self.applied_options
                .lock()
                .unwrap()
                .push(r.connection.channel.advanced.clone());
        }
        let terms = match r.work {
            ProviderWork::Recognize(RecognitionRequest {
                audio: RecognitionAudio::Live(input),
                ..
            }) if r.connection.channel.supports_live() => {
                self.live_connections.fetch_add(1, SeqCst);
                return answer(Ok(Box::pin(Loopback {
                    input,
                    sink: self.provider_audio.clone(),
                    samples: vec![],
                    total: 0,
                    done: false,
                }) as BoxStream<'static, _>));
            }
            ProviderWork::Recognize(req) => {
                if let RecognitionAudio::Complete(pcm) = req.audio {
                    self.provider_audio.lock().unwrap().push(pcm.0)
                }
                req.vocabulary
            }
            ProviderWork::Generate { messages, .. } => messages
                .into_iter()
                .flat_map(|m| {
                    m.content.into_iter().filter_map(|c| match c {
                        ProviderContent::Text(t) => Some(t),
                        ProviderContent::Attachment { bytes, .. } => {
                            Some(String::from_utf8(bytes).unwrap())
                        }
                        ProviderContent::Audio(pcm) => {
                            self.provider_audio.lock().unwrap().push(pcm.0);
                            None
                        }
                    })
                })
                .collect(),
            ProviderWork::Synthesize { text, .. } => vec![text],
        };
        if self.stream_delay.blocked.load(SeqCst) {
            let delay = self.stream_delay.clone();
            let sent = self.sent_from_stream.clone();
            let work = Box::pin(async move {
                delay.wait().await;
                *sent.lock().unwrap() = terms;
            });
            return answer(Ok(
                Box::pin(DeferredSend(Some(work))) as BoxStream<'static, _>
            ));
        }
        let role = r.connection.role;
        self.requests.lock().unwrap().push((role, terms));
        if self.paused.load(SeqCst)
            || self.requests.lock().unwrap().len() as u64 > self.block_after.load(SeqCst)
        {
            return answer(Ok(self.blocked.open()));
        }
        let response = self
            .answers
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Ok("Ferris arrived".into()));
        let usage = ProviderEvent::Usage(ProviderUsage {
            cached_input_tokens: Some(3),
            cache_write_tokens: Some(1),
            input_tokens: Some(12),
            output_tokens: Some(2),
            input_audio: None,
            output_audio: None,
        });
        answer(response.map(|text| {
            if role == ProviderRole::Tts {
                return feed([Ok(ProviderEvent::Audio(frame(0))), Ok(usage)]);
            }
            feed([
                Ok(ProviderEvent::Text(TextUpdate {
                    segment: 0,
                    status: TextStatus::Provisional,
                    text: "Draft".into(),
                })),
                Ok(ProviderEvent::Text(TextUpdate {
                    segment: 0,
                    status: TextStatus::Final,
                    text,
                })),
                Ok(usage),
            ])
        }))
    }
}
impl LocalModelCatalog for Lab {
    fn inspect(
        &self,
        model: LocalModelId,
    ) -> BoxFuture<'_, Result<LocalModelDetails, LocalModelError>> {
        if !self.models.lock().unwrap().iter().any(|m| m.id == model) {
            return answer(Err(LocalModelError::NotFound));
        }
        answer(Ok(LocalModelDetails {
            model,
            repository: None,
            card: None,
            files: vec![LocalModelFile {
                path: "fixture.bin".into(),
                size_bytes: 300,
            }],
        }))
    }
    fn test(
        &self,
        model: InstalledModel,
    ) -> BoxFuture<'_, Result<LocalModelTest, LocalModelError>> {
        if !self
            .models
            .lock()
            .unwrap()
            .iter()
            .any(|m| m.installed.as_ref() == Some(&model))
        {
            return answer(Err(LocalModelError::StaleGeneration));
        }
        let expected_text = "Hello. This is a test of the Voxtrail speech-to-text system.";
        answer(Ok(LocalModelTest {
            model,
            audio_ms: 3700,
            load_ms: 25,
            transcribe_ms: 80,
            backend: "fixture".into(),
            expected_text: expected_text.into(),
            transcribed_text: "Hello, this is a test".into(),
        }))
    }
    fn browse(
        &self,
        _: PageRequest,
    ) -> BoxFuture<'_, Result<LocalModelCatalogPage, LocalModelError>> {
        answer(Ok(LocalModelCatalogPage {
            default_location: LocationId(1),
            location: *self.destination.lock().unwrap(),
            models: storage::list(self.models.lock().unwrap().clone()),
        }))
    }
    fn change(
        &self,
        c: LocalModelChange,
    ) -> BoxStream<'static, Result<LocalModelEvent, LocalModelError>> {
        if matches!(&c,LocalModelChange::Install{model,..} if model.0==WAKE_MODEL_ID) {
            self.wake_missing.store(false, SeqCst);
        }
        if let LocalModelChange::Relocate { destination } = c {
            *self.destination.lock().unwrap() = destination
        }
        feed([
            Ok(LocalModelEvent::Verifying),
            Ok(LocalModelEvent::Complete),
        ])
    }
}
struct Lease(Arc<Mutex<Vec<String>>>);
impl RuntimeLease for Lease {
    fn recognize(
        &self,
        r: RecognitionRequest,
    ) -> BoxStream<'static, Result<TextUpdate, ProviderError>> {
        *self.0.lock().unwrap() = r.vocabulary;
        feed([Ok(TextUpdate {
            segment: 0,
            status: TextStatus::Final,
            text: "ferris arrived".into(),
        })])
    }
}
pub(super) type Endpoints = Arc<Mutex<VecDeque<Result<Option<String>, LocalModelError>>>>;
struct Detector(Endpoints, Arc<Mutex<Vec<Vec<i16>>>>, Arc<Stall>);
impl WakeDetector for Detector {
    fn accept(
        &mut self,
        pcm: NormalizedPcm,
    ) -> BoxFuture<'_, Result<Option<String>, LocalModelError>> {
        self.1.lock().unwrap().push(pcm.0);
        let endpoint = self.0.lock().unwrap().pop_front().unwrap_or(Ok(None));
        Box::pin(async move {
            self.2.wait().await;
            endpoint
        })
    }
}
impl LocalAsrRuntime for Lab {
    fn acquire_wake(&self) -> BoxFuture<'_, Result<Box<dyn WakeDetector>, LocalModelError>> {
        if self.wake_missing.load(SeqCst) {
            return answer(Err(LocalModelError::NotFound));
        }
        answer(Ok(Box::new(Detector(
            self.wake_answers.clone(),
            self.wake_input.clone(),
            self.wake_delay.clone(),
        )) as Box<dyn WakeDetector>))
    }
    fn acquire(
        &self,
        m: InstalledModel,
    ) -> BoxFuture<'_, Result<Box<dyn RuntimeLease>, LocalModelError>> {
        assert!(
            self.models
                .lock()
                .unwrap()
                .iter()
                .any(|i| i.installed.as_ref() == Some(&m))
        );
        answer(Ok(
            Box::new(Lease(self.local_terms.clone())) as Box<dyn RuntimeLease>
        ))
    }
}

/// Pull-driven transports first await a handshake, then send the request.
struct DeferredSend(Option<BoxFuture<'static, ()>>);
impl Stream for DeferredSend {
    type Item = Result<ProviderEvent, ProviderError>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let Some(work) = &mut self.0 else {
            return Poll::Ready(None);
        };
        std::task::ready!(work.as_mut().poll(cx));
        self.0 = None;
        Poll::Ready(Some(Ok(ProviderEvent::Text(TextUpdate {
            segment: 0,
            status: TextStatus::Final,
            text: "Result".into(),
        }))))
    }
}

struct Loopback {
    sink: Arc<Mutex<Vec<Vec<i16>>>>,
    samples: Vec<i16>,
    input: BoxStream<'static, Result<AudioFrame, ProviderError>>,
    total: usize,
    done: bool,
}
impl Stream for Loopback {
    type Item = Result<ProviderEvent, ProviderError>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.done {
            return Poll::Ready(None);
        }
        let status = match std::task::ready!(self.input.as_mut().poll_next(cx)) {
            Some(Ok(frame)) => {
                self.samples
                    .extend(frame.samples.iter().map(|s| (s * 32768.).round() as i16));
                self.total += frame.samples.len();
                TextStatus::Provisional
            }
            Some(Err(e)) => return Poll::Ready(Some(Err(e))),
            None => {
                self.done = true;
                let samples = std::mem::take(&mut self.samples);
                self.sink.lock().unwrap().push(samples);
                TextStatus::Final
            }
        };
        Poll::Ready(Some(Ok(ProviderEvent::Text(TextUpdate {
            segment: 0,
            status,
            text: format!("Heard {}", self.total),
        }))))
    }
}
