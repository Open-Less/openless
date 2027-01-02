use super::recording::Recording;
use super::*;
use crate::providers::Reply;
use openless_values::NormalizedPcm;
use std::time::Duration;

pub(crate) struct Entry {
    pub row: DictationRecord,
    pub usage: Vec<UsageEntry>,
    pub(crate) materials: Option<(crate::document::Grant, Vec<RetainedMaterial>)>,
    retain: bool,
    recording: Option<Recording>,
}
impl Entry {
    pub fn audio(&mut self, core: &Core, pcm: &NormalizedPcm) {
        if self.retain && !pcm.0.is_empty() {
            self.recording
                .get_or_insert_with(|| Recording::start(core))
                .push(pcm);
        }
        self.row.duration += Duration::from_nanos(pcm.0.len() as u64 * 62_500);
    }
    pub fn writing(&self) -> bool {
        self.recording.as_ref().is_some_and(Recording::busy)
    }
    pub async fn room(&mut self) {
        if let Some(rec) = &mut self.recording
            && rec.busy()
        {
            rec.ready().await;
        } else {
            std::future::pending().await
        }
    }
    pub fn take(&mut self, reply: Reply, recognition: bool) -> String {
        self.usage.extend(reply.usage.into_iter().map(|mut usage| {
            usage.purpose = match self.row.source {
                RecordSource::Qa => UsagePurpose::Ask,
                RecordSource::QuickNote => UsagePurpose::QuickNote,
                RecordSource::SelectionPolish => UsagePurpose::Selection,
                RecordSource::SelectionVoiceEdit | RecordSource::VoiceEdit => {
                    UsagePurpose::VoiceEdit
                }
                RecordSource::Dictation => usage.purpose,
            };
            usage
        }));
        let pipeline = &mut self.row.pipeline;
        pipeline.mode.get_or_insert_with(|| reply.mode.to_owned());
        if recognition {
            pipeline.recognition = reply.stage;
            self.row.recognition_channel = Some(reply.channel);
            let old = &mut self.row.original_text;
            if old.ends_with(|c: char| c.is_ascii_alphanumeric())
                && reply.text.starts_with(|c: char| c.is_ascii_alphanumeric())
            {
                old.push(' ');
            }
            old.push_str(&reply.text);
        } else {
            pipeline.polish = reply.stage;
            self.row.polish_channel = Some(reply.channel)
        }
        reply.text
    }
}
impl Core {
    pub async fn entry(&self, source: RecordSource) -> ResultOf<Entry> {
        let state = self.ports.storage.history.state().await.map_err(Store)?;
        Ok(Entry {
            row: DictationRecord {
                pipeline: Default::default(),
                source,
                delivery: None,
                application: None,
                id: RecordId(self.id().0),
                revision: Revision(1),
                captured_at: self.ports.lifecycle.clock.wall_time(),
                duration: Duration::ZERO,
                original_text: String::new(),
                final_text: String::new(),
                word_count: 0,
                style: None,
                recognition_channel: None,
                polish_channel: None,
                recording: None,
            },
            usage: vec![],
            materials: None,
            retain: source == RecordSource::QuickNote
                || state.retention != RecordingRetention::Disabled,
            recording: None,
        })
    }
    pub async fn record(&self, mut entry: Entry, text: String) -> ResultOf {
        let _guard = self.history.recording_writes.lock().await;
        let row = &mut entry.row;
        row.word_count = openless_domain_history::word_count(&text);
        row.final_text = text;
        for usage in &mut entry.usage {
            usage.record = Some(row.id)
        }
        let mut recording_error = None;
        let source = row.source;
        if let Some(rec) = entry.recording
            && (source == RecordSource::QuickNote
                || self
                    .ports
                    .storage
                    .history
                    .state()
                    .await
                    .map_err(Store)?
                    .retention
                    != RecordingRetention::Disabled)
        {
            match rec.publish().await {
                Ok(id) => row.recording = Some(id),
                Err(e) => recording_error = Some(error(Error::Audio(e))),
            }
        }
        let recording = row.recording;
        let id = row.id;
        // Revalidate after waiting on recording I/O. The store commits the
        // dictation and any still-authorized private previews atomically.
        let change = HistoryChange::Capture {
            record: entry.row,
            usage: entry.usage,
        };
        let result = if let Some((grant, items)) = entry.materials
            && grant.check(self).await.is_ok()
        {
            self.ports
                .storage
                .history
                .capture_with_materials(
                    HistoryCommit {
                        operation: self.id(),
                        change,
                    },
                    items,
                )
                .await
                .map_err(Store)
                .map(|()| self.changed(Feature::History))
        } else {
            self.write(self.id(), change).await
        };
        if result.is_err()
            && let Some(recording) = recording
            && self
                .ports
                .storage
                .history
                .read(id)
                .await
                .is_ok_and(|row| row.is_none_or(|r| r.recording != Some(recording)))
        {
            let _ = self.ports.storage.recordings.remove(recording).await;
        }
        result?;
        if let Some(settings) = self
            .events
            .read(|s| s.saved.as_ref().map(|p| p.settings.desktop.clone()))
        {
            self.prune(&settings, Some(source)).await?;
            self.changed(Feature::History)
        }
        if let Some(e) = recording_error {
            return Err(e);
        }
        Ok(())
    }
}
