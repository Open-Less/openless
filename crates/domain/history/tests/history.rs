use futures::executor::block_on;
use openless_domain_history::*;
use openless_history_contract::*;
use openless_providers_contract::*;
use openless_values::*;
use std::{
    pin::Pin,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll},
    time::Duration as D,
};

fn row(i: u64) -> DictationRecord {
    DictationRecord {
        pipeline: Default::default(),
        delivery: None,
        source: RecordSource::Dictation,
        application: None,
        id: RecordId(i),
        revision: Revision(3),
        captured_at: WallTimestamp((i * 1000) as i64),
        duration: D::from_millis(900),
        original_text: "raw".into(),
        final_text: format!("Note {i}"),
        word_count: 2,
        style: None,
        recognition_channel: Some(ChannelId(2)),
        polish_channel: None,
        recording: Some(RecordingId(i)),
    }
}
fn usage(i: u64) -> UsageEntry {
    UsageEntry {
        provenance: UsageProvenance {
            input_accounting: Some(CacheInputAccounting::Inclusive),
            ..Default::default()
        },
        role: None,
        speech_chars: None,
        purpose: UsagePurpose::Other,
        cached_input_tokens: None,
        cache_write_tokens: None,
        occurred_at: WallTimestamp((i * 1000) as i64),
        channel: ChannelId(2),
        service: "service".into(),
        model: None,
        record: Some(RecordId(i)),
        input_tokens: Some(4),
        output_tokens: None,
        input_audio: Some(D::from_secs(1)),
        output_audio: None,
    }
}
struct Memory {
    records: Mutex<Vec<DictationRecord>>,
    pending: Mutex<Vec<RecordingId>>,
    unavailable: AtomicBool,
    audio: Mutex<Vec<RecordingId>>,
    ledger: Mutex<Vec<UsageEntry>>,
}
impl Memory {
    fn new() -> Self {
        Self {
            records: Mutex::new(vec![row(3), row(2), row(1)]),
            pending: Mutex::default(),
            unavailable: AtomicBool::new(false),
            audio: Mutex::new(vec![RecordingId(1), RecordingId(2), RecordingId(3)]),
            ledger: Mutex::new(vec![usage(1), usage(2), usage(3)]),
        }
    }
}
fn page<T: Clone>(items: &[T], req: PageRequest) -> Page<T> {
    let start = req.after.map_or(0, |v| v.0.parse().unwrap());
    let end = items.len().min(start + 1);
    Page {
        items: items[start..end].to_vec(),
        next: (end < items.len()).then(|| PageCursor(end.to_string())),
    }
}
impl HistoryStore for Memory {
    fn state(&self) -> BoxFuture<'_, Result<HistoryState, HistoryError>> {
        Box::pin(async {
            Ok(HistoryState {
                retention: RecordingRetention::KeepFor(D::from_secs(1)),
                retention_revision: Revision(1),
            })
        })
    }
    fn read(&self, id: RecordId) -> BoxFuture<'_, Result<Option<DictationRecord>, HistoryError>> {
        Box::pin(async move {
            Ok(self
                .records
                .lock()
                .unwrap()
                .iter()
                .find(|r| r.id == id)
                .cloned())
        })
    }
    fn search(
        &self,
        q: HistoryQuery,
    ) -> BoxFuture<'_, Result<Page<DictationRecord>, HistoryError>> {
        Box::pin(async move {
            let rows: Vec<_> = self
                .records
                .lock()
                .unwrap()
                .iter()
                .filter(|r| {
                    q.text
                        .as_ref()
                        .is_none_or(|text| r.final_text.contains(text))
                })
                .cloned()
                .collect();
            Ok(page(&rows, q.page))
        })
    }
    fn usage(&self, q: UsageQuery) -> BoxFuture<'_, Result<Page<UsageEntry>, HistoryError>> {
        Box::pin(async move { Ok(page(&self.ledger.lock().unwrap(), q.page)) })
    }
    fn activity(
        &self,
        days: Vec<TimeRange>,
    ) -> BoxFuture<'_, Result<Vec<ActivityBucket>, HistoryError>> {
        // Three sessions occurred. One was removed before the profile was upgraded.
        Box::pin(async move {
            Ok(days
                .into_iter()
                .map(|time| ActivityBucket {
                    time,
                    dictation_count: 3,
                    word_count: 8,
                    duration: D::from_millis(3200),
                })
                .collect())
        })
    }
    fn recordings_due_for_removal(
        &self,
        p: PageRequest,
    ) -> BoxFuture<'_, Result<Page<RecordingId>, HistoryError>> {
        Box::pin(async move { Ok(page(&self.pending.lock().unwrap(), p)) })
    }
    fn commit(&self, c: HistoryCommit) -> BoxFuture<'_, Result<(), HistoryError>> {
        Box::pin(async move {
            let mut rows = self.records.lock().unwrap();
            let mut pending = self.pending.lock().unwrap();
            match c.change {
                HistoryChange::Delete {
                    record,
                    expected_revision,
                } => {
                    let index = rows
                        .iter()
                        .position(|r| r.id == record)
                        .ok_or(HistoryError::NotFound)?;
                    if rows[index].revision != expected_revision {
                        return Err(HistoryError::Conflict {
                            current: rows[index].revision,
                        });
                    }
                    pending.extend(rows.remove(index).recording);
                }
                HistoryChange::DetachRecording {
                    record,
                    expected_revision,
                    recording,
                } => {
                    let row = rows.iter_mut().find(|r| r.id == record).unwrap();
                    if row.revision != expected_revision || row.recording != Some(recording) {
                        return Err(HistoryError::InvalidChange);
                    }
                    pending.extend(row.recording.take());
                }
                HistoryChange::AcknowledgeRecordingRemoval(id) => {
                    pending.retain(|item| *item != id)
                }
                HistoryChange::RecordUsage(usage) => self.ledger.lock().unwrap().extend(usage),
                HistoryChange::Reprocess {
                    record,
                    usage,
                    expected_revision,
                } => {
                    let old = rows.iter_mut().find(|r| r.id == record.id).unwrap();
                    if expected_revision != old.revision {
                        return Err(HistoryError::Conflict {
                            current: old.revision,
                        });
                    }
                    if record.revision.0 != expected_revision.0 + 1 {
                        return Err(HistoryError::InvalidChange);
                    }
                    *old = record;
                    self.ledger.lock().unwrap().extend(usage);
                }
                _ => panic!("unexpected history mutation"),
            }
            Ok(())
        })
    }
}
struct Items<T>(std::vec::IntoIter<T>);
impl<T: Unpin> Stream for Items<T> {
    type Item = T;
    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<T>> {
        Poll::Ready(self.0.next())
    }
}
impl RecordingStore for Memory {
    fn write(&self, _: RecordingWrite) -> BoxFuture<'_, Result<(), RecordingError>> {
        unreachable!()
    }
    fn read(
        &self,
        id: RecordingId,
    ) -> BoxFuture<'_, Result<BoxStream<'static, Result<AudioFrame, RecordingError>>, RecordingError>>
    {
        Box::pin(async move {
            if !self.audio.lock().unwrap().contains(&id) {
                return Err(RecordingError::NotFound);
            }
            Ok(Box::pin(Items(
                vec![Ok(AudioFrame {
                    sequence: SequenceNo(0),
                    timestamp: MonotonicTick(1),
                    sample_rate: 16000.try_into().unwrap(),
                    channels: 1.try_into().unwrap(),
                    samples: vec![0.25],
                    discontinuity: false,
                })]
                .into_iter(),
            )) as BoxStream<_>)
        })
    }
    fn remove(&self, id: RecordingId) -> BoxFuture<'_, Result<(), RecordingError>> {
        Box::pin(async move {
            if self.unavailable.load(Ordering::Relaxed) {
                return Err(RecordingError::Unavailable);
            }
            self.audio.lock().unwrap().retain(|v| *v != id);
            Ok(())
        })
    }
}

#[test]
fn paged_search_then_delete_and_retry_interrupted_retention() {
    block_on(async {
        let db = Memory::new();
        let history = History::new(&db, &db);
        let mut id = 0;
        let mut op = || {
            id += 1;
            OperationId(id)
        };
        let result = history
            .find(Some("Note 2".into()), None, None)
            .await
            .unwrap();
        assert_eq!(result, vec![row(2)]);
        db.unavailable.store(true, Ordering::Relaxed);
        assert_eq!(
            history.cleanup(WallTimestamp(3000), &mut op).await,
            Err(Error::Audio(RecordingError::Unavailable))
        );
        assert!(db.records.lock().unwrap()[1].recording.is_none());
        assert!(db.records.lock().unwrap()[0].recording.is_some());
        db.unavailable.store(false, Ordering::Relaxed);
        history.cleanup(WallTimestamp(3000), &mut op).await.unwrap();
        assert_eq!(*db.audio.lock().unwrap(), vec![RecordingId(3)]);
        assert!(db.pending.lock().unwrap().is_empty());
        history
            .delete(
                &[(RecordId(1), Revision(3)), (RecordId(3), Revision(3))],
                &mut op,
            )
            .await
            .unwrap();
        assert!(db.audio.lock().unwrap().is_empty());
        assert_eq!(db.records.lock().unwrap()[0].id, RecordId(2));
        assert_eq!(db.records.lock().unwrap().len(), 1);
    })
}

#[test]
fn daily_report_excludes_end_and_groups_apps_and_provider_cost_inputs() {
    block_on(async {
        let db = Memory::new();
        {
            let mut rows = db.ledger.lock().unwrap();
            let row = rows
                .iter_mut()
                .find(|u| u.occurred_at == WallTimestamp(1000))
                .unwrap();
            row.cached_input_tokens = Some(3);
            row.cache_write_tokens = Some(1);
        }
        let day = TimeRange {
            start_inclusive: WallTimestamp(1000),
            end_exclusive: WallTimestamp(3000),
        };
        let report = History::new(&db, &db)
            .report(day, |id| {
                if id == RecordId(1) {
                    Some("Mail".into())
                } else {
                    None
                }
            })
            .await
            .unwrap();
        assert_eq!(
            (
                report.activity.dictation_count,
                report.activity.duration,
                report.activity.word_count
            ),
            (3, D::from_millis(3200), 8)
        );
        assert_eq!(report.applications["Mail"].word_count, 2);
        let service = &report.providers["service"];
        assert_eq!(service.cached_input_tokens, Some(3));
        assert_eq!(service.cache_write_tokens, Some(1));
        assert_eq!(service.cache_hit_percent(), Some(75.0));
        assert_eq!(report.providers["service"].input_tokens, 8);
        assert_eq!(report.providers["service"].input_audio, D::from_secs(2));
    })
}
struct FakeAi;
impl ProviderTransport for FakeAi {
    fn probe(&self, _: ProviderConnection) -> BoxFuture<'_, Result<(), ProviderError>> {
        unreachable!()
    }
    fn list_models(
        &self,
        _: ProviderConnection,
    ) -> BoxFuture<'_, Result<Vec<ProviderModel>, ProviderError>> {
        unreachable!()
    }
    fn start(
        &self,
        req: ProviderRequest,
    ) -> BoxFuture<
        '_,
        Result<BoxStream<'static, Result<ProviderEvent, ProviderError>>, ProviderError>,
    > {
        Box::pin(async move {
            let text = match req.work {
                ProviderWork::Recognize(RecognitionRequest {
                    audio: RecognitionAudio::Live(mut stream),
                    language,
                    vocabulary,
                }) => {
                    assert_eq!(language, Some(LanguageTag("zh".into())));
                    assert_eq!(vocabulary, ["Ferris"]);
                    assert_eq!(req.connection.channel.service.0, "asr");
                    let frame = std::future::poll_fn(|cx| stream.as_mut().poll_next(cx))
                        .await
                        .unwrap()?;
                    assert_eq!(frame.samples, vec![0.25]);
                    "Reheard"
                }
                ProviderWork::Generate { messages, .. } => {
                    assert_eq!(req.connection.channel.service.0, "llm");
                    assert!(
                        matches!(messages.last().unwrap().content.first(),Some(ProviderContent::Text(t)) if t.starts_with("<speech>") && t.contains("Reheard again") && t.ends_with("</speech>"))
                    );
                    "<think>hidden</think>Polished"
                }
                _ => panic!("wrong provider operation"),
            };
            let mut events = vec![
                Ok(ProviderEvent::Text(TextUpdate {
                    segment: 0,
                    text: "draft".into(),
                    status: TextStatus::Provisional,
                })),
                Ok(ProviderEvent::Text(TextUpdate {
                    segment: 0,
                    text: text.into(),
                    status: TextStatus::Final,
                })),
                Ok(ProviderEvent::Usage(ProviderUsage {
                    cached_input_tokens: Some(3),
                    cache_write_tokens: Some(1),
                    input_tokens: Some(7),
                    output_tokens: Some(2),
                    input_audio: None,
                    output_audio: None,
                })),
            ];
            if text == "Reheard" {
                events.push(Ok(ProviderEvent::Text(TextUpdate {
                    segment: 1,
                    text: "again".into(),
                    status: TextStatus::Final,
                })));
            }
            Ok(Box::pin(Items(events.into_iter())) as BoxStream<_>)
        })
    }
}
#[test]
fn reprocess_replaces_provisional_text_and_bills_the_selected_channel_once() {
    block_on(async {
        let db = Memory::new();
        let h = History::new(&db, &db);
        for (i, role, service) in [
            (3, ProviderRole::Asr, "asr"),
            (4, ProviderRole::LanguageModel, "llm"),
        ] {
            let channel = Channel {
                id: ChannelId(i + 10),
                name: service.into(),
                role,
                enabled: true,
                priority: 1,
                target: ChannelTarget::Cloud(CloudChannel {
                    advanced: Default::default(),
                    service: ServiceId(service.into()),
                    endpoint: None,
                    model: None,
                    credential: None,
                }),
            };
            let mode = if i == 3 {
                ReprocessMode::Retranscribe {
                    channel: channel.id,
                }
            } else {
                ReprocessMode::Repolish {
                    channel: channel.id,
                }
            };
            let pending = h
                .prepare(
                    HistoryCommand::Reprocess {
                        record: RecordId(1),
                        expected_revision: Revision(i),
                        mode,
                    },
                    &channel,
                    Inference::Cloud(&FakeAi),
                    WallTimestamp(5000),
                    ReprocessContext {
                        language: Some(LanguageTag("zh".into())),
                        vocabulary: vec!["Ferris".into()],
                        instruction: None,
                    },
                )
                .await
                .unwrap();
            h.reprocess(OperationId(i), pending).await.unwrap();
        }
        let r = HistoryStore::read(&db, RecordId(1)).await.unwrap().unwrap();
        assert_eq!(
            (r.original_text.as_str(), r.final_text.as_str()),
            ("Reheard again", "Polished")
        );
        assert_eq!(r.word_count, 1);
        assert_eq!(r.recognition_channel, Some(ChannelId(13)));
        assert_eq!(r.polish_channel, Some(ChannelId(14)));
        assert_eq!(db.ledger.lock().unwrap().len(), 5);
        let channel = Channel {
            id: ChannelId(14),
            name: "Editor".into(),
            role: ProviderRole::LanguageModel,
            target: ChannelTarget::Cloud(CloudChannel {
                advanced: Default::default(),
                service: ServiceId("llm".into()),
                endpoint: None,
                model: None,
                credential: None,
            }),
            enabled: true,
            priority: 0,
        };
        let pending = h
            .prepare(
                HistoryCommand::Preview {
                    record: r.id,
                    expected_revision: r.revision,
                    mode: ReprocessMode::Repolish {
                        channel: channel.id,
                    },
                    style: Some(StyleId(7)),
                },
                &channel,
                Inference::Cloud(&FakeAi),
                WallTimestamp(5001),
                ReprocessContext {
                    instruction: Some("Reformat as a note".into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let preview = h.reprocess(OperationId(51), pending).await.unwrap();
        assert_eq!(HistoryStore::read(&db, r.id).await.unwrap(), Some(r));
        assert_eq!(preview.style, Some(StyleId(7)));
        h.apply_preview(OperationId(52), preview.clone())
            .await
            .unwrap();
        assert_eq!(
            HistoryStore::read(&db, preview.id).await.unwrap(),
            Some(preview.clone())
        );
        assert_eq!(
            h.apply_preview(OperationId(53), preview).await,
            Err(Error::Store(HistoryError::Conflict {
                current: Revision(6)
            }))
        );
        let ledger = db.ledger.lock().unwrap();
        assert_eq!(ledger.len(), 6);
        assert_eq!(ledger[4].input_tokens, Some(7));
        assert_eq!(ledger[4].channel, ChannelId(14));
    })
}

struct Local;
impl RuntimeLease for Local {
    fn recognize(
        &self,
        request: RecognitionRequest,
    ) -> BoxStream<'static, Result<TextUpdate, ProviderError>> {
        assert!(matches!(request.audio, RecognitionAudio::Live(_)));
        Box::pin(Items(
            vec![Ok(TextUpdate {
                segment: 0,
                text: "会议 notes".into(),
                status: TextStatus::Final,
            })]
            .into_iter(),
        ))
    }
}
#[test]
fn local_retranscription_obeys_model_and_revision_and_records_usage() {
    block_on(async {
        let db = Memory::new();
        let history = History::new(&db, &db);
        let model = LocalModelId("speech".into());
        let channel = Channel {
            id: ChannelId(9),
            name: "Local".into(),
            role: ProviderRole::Asr,
            enabled: true,
            priority: 0,
            target: ChannelTarget::LocalAsr {
                model: model.clone(),
            },
        };
        let run = |revision, model: LocalModelId| {
            history.prepare(
                HistoryCommand::Reprocess {
                    record: RecordId(1),
                    expected_revision: Revision(revision),
                    mode: ReprocessMode::Retranscribe {
                        channel: ChannelId(9),
                    },
                },
                &channel,
                Inference::Local {
                    model,
                    lease: &Local,
                },
                WallTimestamp(6000),
                ReprocessContext::default(),
            )
        };
        assert_eq!(
            run(1, model.clone()).await.map(drop),
            Err(Error::Store(HistoryError::Conflict {
                current: Revision(3)
            }))
        );
        assert_eq!(
            run(3, LocalModelId("other".into())).await.map(drop),
            Err(Error::Provider(ProviderError::InvalidConfiguration))
        );
        let pending = run(3, model).await.unwrap();
        history.reprocess(OperationId(1), pending).await.unwrap();
        let r = HistoryStore::read(&db, RecordId(1)).await.unwrap().unwrap();
        assert_eq!(r.word_count, 3);
        assert_eq!(word_count("会议 notes"), 3);
        assert_eq!(r.revision, Revision(4));
        assert_eq!(r.final_text, "会议 notes");
        let ledger = db.ledger.lock().unwrap();
        assert_eq!(ledger.len(), 4);
        assert_eq!(ledger[3].input_audio, Some(D::from_millis(900)));
    })
}

#[test]
fn cache_coverage_follows_only_comparable_language_and_multimodal_reports() {
    block_on(async {
        let db = Memory::new();
        let row = |role, accounting, input, read, write| {
            let mut v = usage(1);
            v.role = role;
            v.provenance.input_accounting = accounting;
            v.input_tokens = input;
            v.cached_input_tokens = read;
            v.cache_write_tokens = write;
            v
        };
        use CacheInputAccounting::*;
        use CacheStatus::*;
        use UsageRole::*;
        let mut rows = vec![
            row(Some(Asr), Some(Inclusive), Some(12), Some(3), None),
            row(Some(Tts), Some(Inclusive), Some(20), Some(10), None),
            row(None, Some(Inclusive), Some(12), Some(5), None),
        ];
        let report = |rows: Vec<UsageEntry>| async {
            *db.ledger.lock().unwrap() = rows;
            History::new(&db, &db)
                .report(
                    TimeRange {
                        start_inclusive: WallTimestamp(0),
                        end_exclusive: WallTimestamp(2000),
                    },
                    |_| None,
                )
                .await
                .unwrap()
                .cache_total()
        };
        assert_eq!(report(rows.clone()).await.cache_status(), [NoEligible]);
        rows.push(row(Some(LanguageModel), Some(Inclusive), None, None, None));
        assert_eq!(report(rows.clone()).await.cache_status(), [Unreported]);
        rows.push(row(Some(Omni), Some(Inclusive), Some(50), None, Some(7)));
        assert_eq!(report(rows.clone()).await.cache_status(), [WriteOnly]);
        rows.push(row(Some(LanguageModel), None, Some(10), Some(2), None));
        rows.push(row(
            Some(LanguageModel),
            Some(ExcludesCache),
            Some(2),
            Some(3),
            None,
        ));
        rows.push(row(
            Some(LanguageModel),
            Some(Inclusive),
            Some(2),
            Some(2),
            Some(1),
        ));
        rows.push(row(Some(Omni), Some(Inclusive), Some(0), Some(0), None));
        assert_eq!(report(rows.clone()).await.cache_status(), [Uncomparable]);
        rows.push(row(Some(Omni), Some(Inclusive), Some(10), Some(0), None));
        let empty = report(rows.clone()).await;
        assert_eq!(empty.cache_hit_percent(), Some(0.0));
        assert_eq!(empty.cache_status(), [ZeroHits, WithWrites, Partial]);
        rows.push(row(
            Some(LanguageModel),
            Some(ExcludesCache),
            Some(5),
            Some(3),
            Some(2),
        ));
        let result = report(rows).await;
        assert_eq!(result.cache_eligible_calls, 8);
        assert_eq!(result.cache_read_calls, 6);
        assert_eq!(result.cache_write_calls, 3);
        assert_eq!(result.cache_sample_calls, 2);
        assert_eq!(
            (result.cache_sample_hits, result.cache_sample_input),
            (3, 20)
        );
        assert_eq!(result.cache_hit_percent(), Some(15.0));
        assert_eq!(result.cache_status(), [WithWrites, Partial]);
        let complete = report(vec![row(
            Some(LanguageModel),
            Some(Inclusive),
            Some(100),
            Some(60),
            None,
        )])
        .await;
        assert!(complete.cache_status().is_empty());
        assert_eq!(complete.cache_hit_percent(), Some(60.0));
    })
}

#[test]
fn model_labels_keep_equal_names_separate_and_never_render_credentials() {
    block_on(async {
        let db = Memory::new();
        *db.ledger.lock().unwrap() = [
            ("alpha", Some("model"), None),
            ("beta", Some("model"), None),
            ("a · b", Some("c"), None),
            ("a", Some("b · c"), None),
            ("same", Some("component"), None),
            ("same", None, Some("component")),
            (
                "https://name:pass@private.invalid",
                Some("sk-secret"),
                Some("Bearer secret"),
            ),
        ]
        .into_iter()
        .map(|(service, model, channel)| {
            let mut entry = usage(1);
            entry.service = service.into();
            entry.model = model.map(str::to_owned);
            entry.provenance.channel = channel.map(str::to_owned);
            entry
        })
        .collect();
        let report = History::new(&db, &db)
            .report(
                TimeRange {
                    start_inclusive: WallTimestamp(0),
                    end_exclusive: WallTimestamp(2000),
                },
                |_| None,
            )
            .await
            .unwrap();
        assert_eq!(report.by_model.len(), 7);
        assert_eq!(report.by_model["alpha · model"].requests, 1);
        assert_eq!(report.by_model["beta · model"].requests, 1);
        assert_eq!(report.by_model[""].requests, 1);
        assert!(report.by_model.values().all(|m| m.requests == 1));
        assert!(
            report
                .providers
                .keys()
                .all(|k| !k.contains("private.invalid"))
        );
    });
}
