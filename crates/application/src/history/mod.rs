mod capture;
mod playback;
mod recording;
mod recovery;
use crate::{Core, Job, Outcome, ResultOf, facade::*, knowledge::instruction, providers::channel};
use OperationError::{History as Store, InvalidInput};
pub(super) use capture::Entry;
use openless_domain_history::{Error, History, Inference, ReprocessContext};
use openless_domain_knowledge::{active_terms, correct};
use openless_history_contract::*;
use openless_providers_contract::ChannelTarget;
use std::{collections::VecDeque, sync::Arc};
use tokio::sync::Mutex;

#[derive(Default)]
pub(super) struct Records {
    pub(super) recovery: recovery::Recovery,
    previews: Mutex<VecDeque<(OperationId, DictationRecord)>>,
    pub(super) recording_writes: Mutex<()>,
}
fn error(e: Error) -> OperationError {
    match e {
        Error::Store(e) => Store(e),
        Error::Provider(e) => OperationError::Provider(e),
        Error::Audio(RecordingError::NotFound) => Store(HistoryError::NotFound),
        Error::Audio(RecordingError::UnsupportedFormat) => {
            OperationError::Audio(dictation::AudioError::UnsupportedFormat)
        }
        Error::Audio(RecordingError::Interrupted) => {
            OperationError::Audio(dictation::AudioError::Interrupted)
        }
        Error::Audio(RecordingError::Conflict | RecordingError::Unavailable) => {
            Store(HistoryError::Unavailable)
        }
    }
}
impl Core {
    fn records(&self) -> History<'_> {
        History::new(
            &*self.ports.storage.history,
            &*self.ports.storage.recordings,
        )
    }
    pub async fn prune(
        &self,
        settings: &openless_lifecycle_contract::DesktopSettings,
        source: Option<RecordSource>,
    ) -> ResultOf {
        self.records()
            .prune_after(
                self.ports.lifecycle.clock.wall_time(),
                settings.history_retention_days,
                settings.history_limit,
                settings.audio_limit,
                source,
                &mut || self.id(),
            )
            .await
            .map_err(error)
    }
    pub async fn cleanup(&self) -> ResultOf {
        self.records()
            .cleanup(self.ports.lifecycle.clock.wall_time(), &mut || self.id())
            .await
            .map_err(error)
    }
    async fn write(&self, operation: OperationId, change: HistoryChange) -> ResultOf {
        self.ports
            .storage
            .history
            .commit(HistoryCommit { operation, change })
            .await
            .map_err(Store)?;
        self.changed(Feature::History);
        Ok(())
    }
    pub async fn usage(&self, usage: Vec<UsageEntry>) -> ResultOf {
        if usage.is_empty() {
            return Ok(());
        }
        self.write(self.id(), HistoryChange::RecordUsage(usage))
            .await
    }
    async fn reprocess(&self, job: &Job, command: HistoryCommand, mode: ReprocessMode) -> Outcome {
        use HistoryCommand::Preview;
        let id = match mode {
            ReprocessMode::Repolish { channel } | ReprocessMode::Retranscribe { channel } => {
                channel
            }
        };
        let cfg = self.configuration().await?;
        let channel = channel(&cfg, id)?;
        let preview = matches!(command, Preview { .. });
        let recognition = matches!(mode, ReprocessMode::Retranscribe { .. });
        let (language, script) = self
            .preferences
            .borrow()
            .as_ref()
            .map(|prefs| (prefs.capture.language.clone(), prefs.capture.script))
            .ok_or(OperationError::Unavailable)?;
        let library = job.wait(self.library_state()).await??;
        let style = match command {
            _ if recognition => None,
            Preview {
                style: Some(id), ..
            } => Some(id),
            _ => library.active_style,
        };
        let pack = style
            .map(|id| {
                library
                    .styles
                    .iter()
                    .find(|p| p.id == id)
                    .ok_or(InvalidInput)
            })
            .transpose()?;
        let context = ReprocessContext {
            language: language.clone(),
            vocabulary: if recognition {
                active_terms(&library, language.as_ref())
            } else {
                Vec::new()
            },
            instruction: pack.map(|p| instruction(&p.document)),
        };
        let lease;
        let inference = match &channel.target {
            ChannelTarget::Cloud(_) => Inference::Cloud(&*self.ports.inference.transport),
            ChannelTarget::LocalAsr { model } => {
                lease = job
                    .wait(self.lease(model))
                    .await?
                    .map_err(OperationError::LocalModel)?;
                Inference::Local {
                    model: model.clone(),
                    lease: &*lease,
                }
            }
        };
        let history = self.records();
        let now = self.ports.lifecycle.clock.wall_time();
        let started = self.ports.lifecycle.clock.monotonic();
        let mut pending = job
            .wait(history.prepare(command, channel, inference, now, context))
            .await?
            .map_err(error)?;
        let draft = &mut pending.record;
        let stage = if recognition {
            &mut draft.pipeline.recognition
        } else {
            &mut draft.pipeline.polish
        };
        stage.latency_ms = self
            .ports
            .lifecycle
            .clock
            .monotonic()
            .0
            .checked_sub(started.0)
            .map(|n| n / 1_000_000);
        if let ChannelTarget::Cloud(cloud) = &channel.target {
            stage.model = openless_domain_providers::resolve(
                &openless_providers_contract::ProviderConnection {
                    role: channel.role,
                    channel: cloud.clone(),
                },
            )
            .ok()
            .and_then(|resolved| resolved.model)
            .or_else(|| stage.model.clone());
        }
        if !recognition {
            let corrected = correct(&library, &draft.final_text, language.as_ref());
            draft.final_text = openless_domain_dictation::convert_script(&corrected, script);
        }
        if let Some(pack) = pack {
            draft.style = Some(pack.id);
            draft.pipeline.style_name = Some(pack.document.name.clone());
            draft.pipeline.style_mode = pack.metadata.base_mode.map(crate::knowledge::mode_name);
        }
        job.commit()?;
        let draft = history.reprocess(job.id, pending).await.map_err(error)?;
        if preview {
            let mut cache = self.history.previews.lock().await;
            if cache.len() == 16 {
                cache.pop_front();
            }
            cache.push_back((job.id, draft.clone()));
        }
        self.changed(Feature::History);
        Ok(OperationOutput::Reprocessed(draft))
    }
    pub async fn history(self: &Arc<Self>, job: &Job, command: HistoryCommand) -> Outcome {
        use HistoryCommand::*;
        let history = self.records();
        match command {
            PreviewMaterial {
                record,
                expected_revision,
                sequence,
            } => {
                let binding = crate::document::Grant::acquire(self).await?;
                let bytes = binding
                    .stage(job, async {
                        self.ports
                            .storage
                            .history
                            .preview_material(record, expected_revision, sequence)
                            .await
                            .map_err(Store)
                    })
                    .await?;
                binding.check(self).await?;
                return Ok(OperationOutput::MaterialPreview(
                    credentials::ProtectedValue(bytes.into()),
                ));
            }
            RemoveMaterial {
                record,
                expected_revision,
                sequence,
            } => {
                job.commit()?;
                self.ports
                    .storage
                    .history
                    .remove_material(record, expected_revision, sequence)
                    .await
                    .map_err(Store)?;
                self.changed(Feature::History)
            }
            Play(id) => self.play(job, id, 0).await?,
            PlayFrom {
                recording,
                position_ms,
            } => self.play(job, recording, position_ms).await?,
            StopPlayback(operation) => {
                self.jobs.cancel_playback(operation);
                self.ports
                    .dictation
                    .playback
                    .stop(operation)
                    .await
                    .map_err(OperationError::Audio)?;
            }
            Export(id) => return self.export(job, id).await.map(OperationOutput::Recording),
            Preview { ref mode, .. } | Reprocess { ref mode, .. } => {
                let selected = mode.clone();
                return self.reprocess(job, command, selected).await;
            }
            DiscardPreview(id) => {
                self.history.previews.lock().await.retain(|(i, _)| *i != id);
            }
            ApplyPreview(id) => {
                let mut cache = self.history.previews.lock().await;
                let index = cache
                    .iter()
                    .position(|(operation, _)| *operation == id)
                    .ok_or(InvalidInput)?;
                job.commit()?;
                let (_, draft) = cache.remove(index).unwrap();
                drop(cache);
                history.apply_preview(job.id, draft).await.map_err(error)?;
                self.changed(Feature::History);
            }
            Delete { .. } | DeleteBatch(_) | DeleteAll { .. } => {
                let dismiss = matches!(
                    command,
                    DeleteAll {
                        source: None | Some(RecordSource::Dictation)
                    }
                );
                let rows = match command {
                    Delete {
                        record,
                        expected_revision,
                    } => vec![(record, expected_revision)],
                    DeleteBatch(rows) => {
                        // Bulk operations belong to History. Only an explicit
                        // note command may authorize deletion of a note.
                        let mut ordinary = Vec::new();
                        for &(id, revision) in &rows {
                            let current = job
                                .wait(self.ports.storage.history.read(id))
                                .await?
                                .map_err(Store)?
                                .ok_or(Store(HistoryError::NotFound))?;
                            if current.revision != revision {
                                return Err(Store(HistoryError::Conflict {
                                    current: current.revision,
                                }));
                            }
                            if openless_domain_history::clearable(&current) {
                                ordinary.push((id, revision))
                            }
                        }
                        ordinary
                    }
                    DeleteAll { source } => job
                        .wait(history.find(None, None, None))
                        .await?
                        .map_err(error)?
                        .into_iter()
                        .filter(|r| match source {
                            Some(s) => r.source == s && r.pipeline.original_source.is_none(),
                            None => openless_domain_history::clearable(r),
                        })
                        .map(|r| (r.id, r.revision))
                        .collect(),
                    _ => unreachable!(),
                };
                job.commit()?;
                let result = history.delete(&rows, &mut || self.id()).await;
                if dismiss && result.is_ok() {
                    self.history.recovery.dismiss_before(job.id)
                }
                self.changed(Feature::History);
                result.map_err(error)?;
            }
            ClearUsage => {
                job.commit()?;
                self.write(job.id, HistoryChange::ClearUsage).await?;
            }
            SetRetention {
                expected_revision,
                retention,
            } => {
                let _guard = self.history.recording_writes.lock().await;
                job.commit()?;
                self.write(
                    job.id,
                    HistoryChange::SetRetention {
                        expected_revision,
                        retention,
                    },
                )
                .await?;
                self.cleanup().await?;
                self.changed(Feature::History);
            }
        }
        Ok(OperationOutput::Completed)
    }
}
