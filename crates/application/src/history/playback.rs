use super::*;
use crate::{next, stream};
use openless_dictation_contract::AudioError;
use openless_domain_dictation::{Normalizer, wav};
use openless_values::{AudioFrame, NormalizedPcm};

struct Reader {
    source: BoxStream<'static, Result<AudioFrame, RecordingError>>,
    normalizer: Option<Normalizer>,
    samples: u64,
    offset: u64,
}
impl Reader {
    async fn read(&mut self) -> ResultOf<Option<NormalizedPcm>> {
        while self.normalizer.is_some() {
            let mut pcm = match next(&mut self.source).await {
                Some(frame) => self
                    .normalizer
                    .as_mut()
                    .unwrap()
                    .push(frame.map_err(|e| error(Error::Audio(e)))?)
                    .map_err(OperationError::Audio)?,
                None => self.normalizer.take().unwrap().finish(),
            };
            let skip = self
                .offset
                .saturating_sub(self.samples)
                .min(pcm.0.len() as u64);
            self.samples += pcm.0.len() as u64;
            pcm.0.drain(..skip as usize);
            if !pcm.0.is_empty() {
                return Ok(Some(pcm));
            }
        }
        if self.samples <= self.offset {
            return Err(InvalidInput);
        }
        Ok(None)
    }
}
impl Core {
    async fn reader(&self, id: RecordingId, position_ms: u64) -> ResultOf<Reader> {
        let source = self
            .ports
            .storage
            .recordings
            .read(id)
            .await
            .map_err(|e| error(Error::Audio(e)))?;
        Ok(Reader {
            source,
            normalizer: Some(Normalizer::default()),
            samples: 0,
            offset: position_ms.checked_mul(16).ok_or(InvalidInput)?,
        })
    }
    pub(super) async fn play(
        self: &Arc<Self>,
        job: &Job,
        recording: RecordingId,
        position_ms: u64,
    ) -> ResultOf {
        let reader = job.wait(self.reader(recording, position_ms)).await??;
        let operation = job.id;
        let audio = stream(futures_util::stream::unfold(Some(reader), |r| async move {
            let mut reader = r?;
            match reader.read().await {
                Ok(Some(pcm)) => Some((Ok(pcm), Some(reader))),
                Ok(None) => None,
                Err(OperationError::Audio(e)) => Some((Err(e), None)),
                Err(_) => Some((Err(AudioError::Interrupted), None)),
            }
        }));
        let playback = &self.ports.dictation.playback;
        let clock = &self.ports.lifecycle.clock;
        let mut playing = playback.play(operation, audio);
        let mut last = None;
        loop {
            let tick = MonotonicTick(clock.monotonic().0.saturating_add(100_000_000));
            tokio::select! {
                biased;
                _=job.cancelled()=>{let _=playback.stop(operation).await;return Err(OperationError::Cancelled)},
                result=&mut playing=>return result.map_err(OperationError::Audio),
                _=clock.sleep_until(tick)=>{
                    if let Some(consumed)=playback.position_ms(operation) && last!=Some(consumed){
                        self.events.emit(EventPayload::PlaybackProgress{operation,recording,position_ms:position_ms.saturating_add(consumed)});
                        last=Some(consumed);
                    }
                }
            }
        }
    }
    pub(super) async fn export(&self, job: &Job, id: RecordingId) -> ResultOf<Vec<u8>> {
        let mut reader = job.wait(self.reader(id, 0)).await??;
        let mut pcm = NormalizedPcm(vec![]);
        while let Some(samples) = job.wait(reader.read()).await?? {
            pcm.0.extend(samples.0)
        }
        wav(&pcm).map_err(OperationError::Audio)
    }
}
