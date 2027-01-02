use super::*;
impl CredentialVault for Lab {
    fn stage(
        &self,
        purpose: SecretPurpose,
        input: ProtectedInput,
    ) -> VaultResult<'_, CredentialRef> {
        let key = CredentialRef(format!("{purpose:?}/{}", self.epoch.fetch_add(1, SeqCst)));
        self.secrets.lock().unwrap().insert(key.clone(), input.0);
        answer(Ok(key))
    }
    fn store(&self, p: SecretPurpose, i: ProtectedInput) -> VaultResult<'_, CredentialRef> {
        let key = CredentialRef(format!("ref-{p:?}"));
        self.secrets.lock().unwrap().insert(key.clone(), i.0);
        answer(Ok(key))
    }
    fn resolve(&self, k: CredentialRef) -> VaultResult<'_, ProtectedValue> {
        answer(
            self.secrets
                .lock()
                .unwrap()
                .get(&k)
                .cloned()
                .map(ProtectedValue)
                .ok_or(CredentialError::Missing),
        )
    }
    fn remove(&self, k: CredentialRef) -> VaultResult<'_, ()> {
        self.secrets.lock().unwrap().remove(&k);
        answer(Ok(()))
    }
}
impl ChannelStore for Lab {
    fn load(&self) -> BoxFuture<'_, Result<ProviderConfiguration, ChannelStoreError>> {
        assert!(self.migrated.load(SeqCst));
        if tokio::runtime::Handle::try_current().is_err() {
            return answer(Err(ChannelStoreError::Unavailable));
        }
        Box::pin(async move {
            self.channel_delay.wait().await;
            Ok(self.channels.lock().unwrap().clone())
        })
    }
    fn save(
        &self,
        mut desired: ProviderConfiguration,
    ) -> BoxFuture<'_, Result<ProviderConfiguration, ChannelStoreError>> {
        if self.reject_save.swap(false, SeqCst) {
            return answer(Err(ChannelStoreError::Unavailable));
        }
        let mut config = self.channels.lock().unwrap();
        if desired.revision != config.revision {
            return answer(Err(ChannelStoreError::Conflict {
                current: config.revision,
            }));
        }
        desired.revision.0 += 1;
        *config = desired.clone();
        answer(Ok(desired))
    }
}
impl KnowledgeStore for Lab {
    fn expression_profile(&self) -> BoxFuture<'_, Result<ExpressionProfile, KnowledgeStoreError>> {
        answer(Ok(self.expression.lock().unwrap().clone()))
    }
    fn save_expression(
        &self,
        expected: Revision,
        samples: Vec<ExpressionSample>,
    ) -> BoxFuture<'_, Result<(), KnowledgeStoreError>> {
        let mut state = self.expression.lock().unwrap();
        if state.revision != expected {
            return answer(Err(KnowledgeStoreError::Conflict {
                current: state.revision,
            }));
        }
        state.revision.0 += 1;
        state.samples = samples;
        answer(Ok(()))
    }
    fn load(&self) -> BoxFuture<'_, Result<KnowledgeState, KnowledgeStoreError>> {
        assert!(self.migrated.load(SeqCst));
        answer(Ok(self.knowledge.lock().unwrap().clone()))
    }
    fn commit(
        &self,
        c: KnowledgeCommit,
    ) -> BoxFuture<'_, Result<KnowledgeState, KnowledgeStoreError>> {
        use KnowledgeChange::*;
        let mut s = self.knowledge.lock().unwrap();
        if c.expected_revision != s.revision {
            return answer(Err(KnowledgeStoreError::Conflict {
                current: s.revision,
            }));
        }
        for change in c.changes {
            match change {
                SaveStyle(p) => {
                    s.styles.retain(|v| v.id != p.id);
                    s.styles.push(p)
                }
                SaveCategory(c) => {
                    s.categories.retain(|v| v.id != c.id);
                    s.categories.push(c)
                }
                SetMembership {
                    application,
                    category,
                } => {
                    s.memberships.retain(|(a, _)| *a != application);
                    s.unassigned.retain(|a| a != &application);
                    if let Some(c) = category {
                        s.memberships.push((application, c))
                    } else {
                        s.unassigned.push(application)
                    }
                }
                DeleteCategory(id) => s.categories.retain(|c| c.id != id),
                DeleteRoutingRule(id) => s.routing_rules.retain(|r| r.id != id),
                SetStyleIcon { style, png } => {
                    s.styles
                        .iter_mut()
                        .find(|p| p.id == style)
                        .unwrap()
                        .metadata
                        .icon_png = png
                }
                DeleteStyle(id) => s.styles.retain(|v| v.id != id),
                SelectStyle(i) => s.active_style = i,
                SaveVocabulary(v) => s.vocabulary.push(v),
                SaveVocabularyPreset(preset) => {
                    s.vocabulary_presets.retain(|p| p.id != preset.id);
                    s.vocabulary_presets.push(preset)
                }
                SaveCorrection(c) => s.corrections.push(c),
                AddSuggestion(v) => s.suggestions.push(v),
                RemoveSuggestion(i) => s.suggestions.retain(|v| v.id != i),
                _ => panic!("unexpected knowledge write"),
            }
        }
        s.revision.0 += 1;
        answer(Ok(s.clone()))
    }
}
pub fn list<T>(items: Vec<T>) -> Page<T> {
    Page { items, next: None }
}
impl Lab {
    fn current(&self, id: RecordId, rev: Revision) -> Result<(), HistoryError> {
        let rows = self.records.lock().unwrap();
        let r = rows
            .iter()
            .find(|r| r.id == id)
            .ok_or(HistoryError::NotFound)?;
        if r.revision != rev {
            return Err(HistoryError::Conflict {
                current: r.revision,
            });
        }
        Ok(())
    }
}
impl HistoryStore for Lab {
    fn for_inference(
        &self,
        mut row: DictationRecord,
    ) -> BoxFuture<'_, Result<DictationRecord, HistoryError>> {
        if let Some(safe) = self.visible_for_inference.lock().unwrap().get(&row.id) {
            row.original_text = safe.clone();
            row.final_text = safe.clone();
        }
        answer(Ok(row))
    }
    fn capture_with_materials(
        &self,
        c: HistoryCommit,
        items: Vec<RetainedMaterial>,
    ) -> BoxFuture<'_, Result<(), HistoryError>> {
        Box::pin(async move {
            let HistoryChange::Capture { record, .. } = &c.change else {
                panic!()
            };
            let id = record.id;
            HistoryStore::commit(self, c).await?;
            self.retained.lock().unwrap().insert(id, items);
            Ok(())
        })
    }
    fn materials(
        &self,
        id: RecordId,
        rev: Revision,
    ) -> BoxFuture<'_, Result<Vec<HistoryMaterial>, HistoryError>> {
        answer(self.current(id, rev).map(|_| {
            self.retained
                .lock()
                .unwrap()
                .get(&id)
                .into_iter()
                .flatten()
                .map(|v| HistoryMaterial {
                    sequence: v.sequence,
                    kind: v.kind,
                    available: v.image.is_some(),
                })
                .collect()
        }))
    }
    fn preview_material(
        &self,
        id: RecordId,
        rev: Revision,
        seq: u32,
    ) -> BoxFuture<'_, Result<Vec<u8>, HistoryError>> {
        answer(self.current(id, rev).and_then(|_| {
            self.retained
                .lock()
                .unwrap()
                .get(&id)
                .and_then(|v| v.iter().find(|m| m.sequence == seq))
                .and_then(|m| m.image.clone())
                .ok_or(HistoryError::NotFound)
        }))
    }
    fn remove_material(
        &self,
        id: RecordId,
        rev: Revision,
        seq: u32,
    ) -> BoxFuture<'_, Result<(), HistoryError>> {
        answer(self.current(id, rev).and_then(|_| {
            self.retained
                .lock()
                .unwrap()
                .get_mut(&id)
                .and_then(|v| v.iter_mut().find(|m| m.sequence == seq))
                .map(|m| m.image = None)
                .ok_or(HistoryError::NotFound)
        }))
    }

    fn state(&self) -> BoxFuture<'_, Result<HistoryState, HistoryError>> {
        assert!(self.migrated.load(SeqCst));
        Box::pin(async move {
            self.entry_delay.wait().await;
            Ok(self.retention.lock().unwrap().clone())
        })
    }
    fn read(&self, id: RecordId) -> BoxFuture<'_, Result<Option<DictationRecord>, HistoryError>> {
        answer(Ok(self
            .records
            .lock()
            .unwrap()
            .iter()
            .find(|r| r.id == id)
            .cloned()))
    }
    fn search(
        &self,
        q: HistoryQuery,
    ) -> BoxFuture<'_, Result<Page<DictationRecord>, HistoryError>> {
        let mut rows: Vec<_> = self
            .records
            .lock()
            .unwrap()
            .iter()
            .filter(|r| {
                q.text.as_ref().is_none_or(|s| r.final_text.contains(s))
                    && q.source.is_none_or(|source| source == r.source)
                    && q.time.as_ref().is_none_or(|t| {
                        t.start_inclusive <= r.captured_at && r.captured_at < t.end_exclusive
                    })
                    && q.channel.is_none_or(|c| {
                        r.recognition_channel == Some(c) || r.polish_channel == Some(c)
                    })
            })
            .cloned()
            .collect();
        rows.sort_by_key(|v| std::cmp::Reverse((v.captured_at, v.id)));
        Box::pin(async move {
            self.history_delay.wait().await;
            if self.reject_history_search.load(SeqCst) {
                return Err(HistoryError::Unavailable);
            }
            paginate(rows, q.page)
        })
    }
    fn usage(&self, q: UsageQuery) -> BoxFuture<'_, Result<Page<UsageEntry>, HistoryError>> {
        let rows = self
            .usage
            .lock()
            .unwrap()
            .iter()
            .filter(|u| {
                q.channel.is_none_or(|id| id == u.channel)
                    && q.time.as_ref().is_none_or(|t| {
                        t.start_inclusive <= u.occurred_at && u.occurred_at < t.end_exclusive
                    })
            })
            .cloned()
            .collect();
        answer(paginate(rows, q.page))
    }
    fn activity(
        &self,
        days: Vec<TimeRange>,
    ) -> BoxFuture<'_, Result<Vec<ActivityBucket>, HistoryError>> {
        answer(Ok(days
            .into_iter()
            .map(|time| {
                let rows = self.records.lock().unwrap();
                let interval = rows.iter().filter(|r| {
                    time.start_inclusive <= r.captured_at && r.captured_at < time.end_exclusive
                });
                ActivityBucket {
                    dictation_count: interval.clone().count() as u64
                        + self.expired_activity.load(SeqCst),
                    word_count: interval.clone().map(|r| r.word_count).sum(),
                    duration: interval.map(|r| r.duration).sum(),
                    time,
                }
            })
            .collect()))
    }
    fn commit(&self, c: HistoryCommit) -> BoxFuture<'_, Result<(), HistoryError>> {
        if self.commit_delay.blocked.load(SeqCst) {
            return Box::pin(async move {
                self.commit_delay.wait().await;
                HistoryStore::commit(self, c).await
            });
        }
        use HistoryChange::*;
        let mut rows = self.records.lock().unwrap();
        let mut ledger = self.usage.lock().unwrap();
        let mut due = self.removed.lock().unwrap();
        match c.change {
            Capture { record, usage } => {
                if self.reject_capture.load(SeqCst) {
                    return answer(Err(HistoryError::Unavailable));
                }
                assert!(rows.iter().all(|r| r.id != record.id));
                rows.push(record);
                ledger.extend(usage)
            }
            Reprocess {
                expected_revision,
                record,
                usage,
            } => {
                let old = rows.iter_mut().find(|r| r.id == record.id).unwrap();
                if expected_revision != old.revision {
                    return answer(Err(HistoryError::Conflict {
                        current: old.revision,
                    }));
                }
                *old = record;
                ledger.extend(usage);
            }
            Delete {
                record,
                expected_revision,
            } => {
                let index = rows.iter().position(|r| r.id == record).unwrap();
                if expected_revision != rows[index].revision {
                    return answer(Err(HistoryError::Conflict {
                        current: rows[index].revision,
                    }));
                }
                due.extend(rows.remove(index).recording)
            }
            ClearUsage => ledger.clear(),
            RecordUsage(usage) => ledger.extend(usage),
            SetRetention {
                expected_revision,
                retention,
            } => {
                let mut s = self.retention.lock().unwrap();
                assert_eq!(expected_revision, s.retention_revision);
                s.retention = retention;
                s.retention_revision.0 += 1;
            }
            DetachRecording {
                record, recording, ..
            } => {
                let row = rows.iter_mut().find(|r| r.id == record).unwrap();
                assert_eq!(row.recording.take(), Some(recording));
                row.revision.0 += 1;
                due.push(recording)
            }
            AcknowledgeRecordingRemoval(i) => due.retain(|r| *r != i),
        }
        answer(Ok(()))
    }
    fn recordings_due_for_removal(
        &self,
        _: PageRequest,
    ) -> BoxFuture<'_, Result<Page<RecordingId>, HistoryError>> {
        answer(Ok(list(self.removed.lock().unwrap().clone())))
    }
}
impl RecordingStore for Lab {
    fn write(&self, mut rec: RecordingWrite) -> BoxFuture<'_, Result<(), RecordingError>> {
        Box::pin(async move {
            let mut frames = vec![];
            while let Some(f) = std::future::poll_fn(|cx| rec.audio.as_mut().poll_next(cx)).await {
                if matches!(f, Err(RecordingError::Interrupted)) {
                    self.recording_aborts.fetch_add(1, SeqCst);
                }
                frames.push(f?);
                self.recording_parts.fetch_add(1, SeqCst);
                self.recording_delay.wait().await;
            }
            self.audio.lock().unwrap().insert(rec.id, frames);
            Ok(())
        })
    }
    fn read(
        &self,
        id: RecordingId,
    ) -> BoxFuture<'_, Result<BoxStream<'static, Result<AudioFrame, RecordingError>>, RecordingError>>
    {
        if self.read_delay.blocked.load(SeqCst) {
            return Box::pin(async move {
                self.read_delay.wait().await;
                RecordingStore::read(self, id).await
            });
        }
        answer(
            self.audio
                .lock()
                .unwrap()
                .get(&id)
                .map(|v| feed(v.iter().cloned().map(Ok)))
                .ok_or(RecordingError::NotFound),
        )
    }
    fn remove(&self, id: RecordingId) -> BoxFuture<'_, Result<(), RecordingError>> {
        self.audio.lock().unwrap().remove(&id);
        answer(Ok(()))
    }
}

fn paginate<T>(items: Vec<T>, request: PageRequest) -> Result<Page<T>, HistoryError> {
    let offset = request
        .after
        .map(|v| v.0.parse::<usize>())
        .transpose()
        .map_err(|_| HistoryError::InvalidChange)?
        .unwrap_or(0);
    let limit = usize::from(request.limit.get());
    let next = (offset.saturating_add(limit) < items.len())
        .then(|| PageCursor((offset + limit).to_string()));
    Ok(Page {
        items: items.into_iter().skip(offset).take(limit).collect(),
        next,
    })
}
