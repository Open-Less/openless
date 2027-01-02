//! The recording store stages bounded PCM windows until the history entry
//! authorizes publication. Dropping an entry is an interruption, never EOF.
use super::*;
use crate::stream;
use futures_util::StreamExt;
use openless_values::{AudioFrame, NormalizedPcm};
use tokio::sync::{mpsc, oneshot};

enum Part {
    Window(NormalizedPcm),
    Publish,
}

pub(super) struct Recording {
    tx: mpsc::Sender<Part>,
    finishing: Option<oneshot::Sender<()>>,
    pending: Option<BoxFuture<'static, ()>>,
    result: oneshot::Receiver<Result<RecordingId, RecordingError>>,
}

impl Recording {
    pub fn start(core: &Core) -> Self {
        let (tx, rx) = mpsc::channel(1);
        let (done, result) = oneshot::channel();
        let (finishing, finalizing) = oneshot::channel();
        let id = RecordingId(core.id().0);
        let storage = core.ports.storage.recordings.clone();
        let mut shutdown = core.shutdown.subscribe();
        let clock = core.ports.lifecycle.clock.clone();
        core.worker(async move {
            let write = storage.write(RecordingWrite {
                id,
                audio: frames(rx),
            });
            // A non-responsive adapter must not prevent shutdown. Allow
            // committed deliveries to drain, including a slow final flush.
            let deadline = async {
                let _ = shutdown.wait_for(|v| *v).await;
                // Start the writer grace period only once the session has
                // authorized publication or dropped its sender.
                let _ = finalizing.await;
                clock
                    .sleep_until(MonotonicTick(
                        clock.monotonic().0.saturating_add(10_000_000_000),
                    ))
                    .await;
            };
            let outcome = tokio::select! {
                biased;
                result = write => result.map(|()| id),
                _ = deadline => Err(RecordingError::Interrupted),
            };
            let _ = done.send(outcome);
        });
        Self {
            tx,
            pending: None,
            result,
            finishing: Some(finishing),
        }
    }
    pub fn push(&mut self, pcm: &NormalizedPcm) {
        if let Err(mpsc::error::TrySendError::Full(window)) =
            self.tx.try_send(Part::Window(pcm.clone()))
        {
            let tx = self.tx.clone();
            self.pending = Some(Box::pin(async move {
                let _ = tx.send(window).await;
            }));
        }
    }
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub async fn ready(&mut self) {
        if let Some(work) = &mut self.pending {
            work.as_mut().await;
            self.pending = None;
        }
    }
    pub async fn publish(mut self) -> Result<RecordingId, RecordingError> {
        drop(self.finishing.take());
        self.ready().await;
        let _ = self.tx.send(Part::Publish).await;
        self.result
            .await
            .unwrap_or(Err(RecordingError::Interrupted))
    }
}

fn frames(rx: mpsc::Receiver<Part>) -> BoxStream<'static, Result<AudioFrame, RecordingError>> {
    // Keep playback frames at 100 ms. Count actual samples so that short
    // final frames at phrase boundaries introduce neither gaps nor overlaps.
    let windows = futures_util::stream::unfold(Some(rx), |state| async move {
        let mut rx = state?;
        match rx.recv().await {
            Some(Part::Window(pcm)) => Some((Ok(pcm), Some(rx))),
            Some(Part::Publish) => None,
            None => Some((Err(RecordingError::Interrupted), None)),
        }
    });
    let pieces = windows.flat_map(|window| {
        let mut offset = 0;
        futures_util::stream::iter(std::iter::from_fn(move || match &window {
            Err(e) if offset == 0 => {
                offset += 1;
                Some(Err(*e))
            }
            Ok(pcm) if offset < pcm.0.len() => {
                let end = (offset + 1600).min(pcm.0.len());
                let samples = pcm.0[offset..end]
                    .iter()
                    .map(|v| f32::from(*v) / 32768.)
                    .collect::<Vec<_>>();
                offset = end;
                Some(Ok(samples))
            }
            _ => None,
        }))
    });
    let mut at = 0;
    stream(pieces.enumerate().map(move |(index, samples)| {
        let samples = samples?;
        let timestamp = MonotonicTick(at);
        at += samples.len() as u64 * 62_500;
        Ok(AudioFrame {
            sequence: SequenceNo(index as u64),
            timestamp,
            sample_rate: 16000.try_into().unwrap(),
            channels: std::num::NonZeroU16::MIN,
            samples,
            discontinuity: false,
        })
    }))
}
