//! Shared CPAL stream lifetime and framing. Each platform resolves its own endpoints.
mod cpal_driver;
pub use cpal_driver::{Cpal, Endpoints, Route, native_error};

use futures::{
    FutureExt, SinkExt, StreamExt,
    channel::{mpsc, oneshot},
    future::{AbortHandle, Abortable, Either, poll_fn, select},
};
use openless_dictation_contract::{AudioCapture, AudioError, AudioPlayback, EchoReference};
use openless_values::{
    AudioFrame, BoxFuture, BoxStream, MonotonicTick, NormalizedPcm, OperationId, SequenceNo,
    SessionId, Stream,
};
use std::{
    collections::HashMap,
    num::{NonZeroU16, NonZeroU32},
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    task::{Context, Poll},
};

pub use openless_dictation_contract::Microphone;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Microphone,
    Preview,
    Reference,
}

/// Dropping a lease tears down its native stream.
pub type Lease = Box<dyn Send>;
pub type Fault = Box<dyn FnMut(AudioError) + Send>;

pub trait Driver: Send + Sync {
    fn microphones(&self) -> Result<Vec<Microphone>, AudioError>;
    fn select(&self, id: Option<String>) -> Result<(), AudioError>;
    fn record(&self, source: Source, input: Input, fault: Fault) -> Result<Lease, AudioError>;
    fn play(&self, output: Output, fault: Fault) -> Result<Lease, AudioError>;
}

pub struct Audio {
    driver: Box<dyn Driver>,
    playing: Mutex<HashMap<OperationId, Playback>>,
}

impl Audio {
    pub fn new(driver: impl Driver + 'static) -> Self {
        Self {
            driver: Box::new(driver),
            playing: Mutex::default(),
        }
    }

    fn start(&self, source: Source) -> Capture {
        // The callback never waits for the consumer. A separate terminal signal
        // must get through even if every frame slot is occupied.
        let (frames, queue) = mpsc::channel(16);
        let (fault, terminal) = failure_channel();
        let input = Input {
            frames,
            sequence: 0,
            dropped: false,
        };
        let started = self.driver.record(source, input, fault);
        let (lease, error) = match started {
            Ok(stream) => (Some(stream), None),
            Err(err) => (None, Some(err)),
        };
        Capture {
            queue,
            terminal,
            lease,
            error,
        }
    }
}

fn failure_channel() -> (Fault, oneshot::Receiver<AudioError>) {
    let (tx, rx) = oneshot::channel();
    let mut sender = Some(tx);
    (
        Box::new(move |error| {
            if let Some(tx) = sender.take() {
                let _ = tx.send(error);
            }
        }),
        rx,
    )
}

pub struct Input {
    frames: mpsc::Sender<AudioFrame>,
    sequence: u64,
    dropped: bool,
}

impl Input {
    pub fn push(&mut self, timestamp: MonotonicTick, rate: u32, channels: u16, samples: Vec<f32>) {
        let (Some(sample_rate), Some(channels)) =
            (NonZeroU32::new(rate), NonZeroU16::new(channels))
        else {
            self.dropped = true;
            return;
        };
        if samples.is_empty() || !samples.len().is_multiple_of(usize::from(channels.get())) {
            self.dropped = true;
            return;
        }
        let frame = AudioFrame {
            sequence: SequenceNo(self.sequence),
            timestamp,
            sample_rate,
            channels,
            samples,
            discontinuity: self.dropped,
        };
        self.sequence += 1;
        self.dropped = self.frames.try_send(frame).is_err();
    }
}

struct Capture {
    queue: mpsc::Receiver<AudioFrame>,
    terminal: oneshot::Receiver<AudioError>,
    lease: Option<Lease>,
    error: Option<AudioError>,
}

impl Stream for Capture {
    type Item = Result<AudioFrame, AudioError>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if let Some(error) = self.error.take() {
            return Poll::Ready(Some(Err(error)));
        }
        if self.lease.is_none() {
            return Poll::Ready(None);
        }
        if let Poll::Ready(fault) = self.terminal.poll_unpin(cx) {
            self.lease.take();
            return Poll::Ready(Some(Err(fault.unwrap_or(AudioError::Interrupted))));
        }
        match self.queue.poll_next_unpin(cx) {
            Poll::Ready(Some(frame)) => Poll::Ready(Some(Ok(frame))),
            Poll::Ready(None) => {
                self.lease.take();
                Poll::Ready(Some(Err(AudioError::Interrupted)))
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

struct Meter(Capture);

impl Stream for Meter {
    type Item = Result<u16, AudioError>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        Pin::new(&mut self.0).poll_next(cx).map(|item| {
            item.map(|frame| {
                frame.map(|frame| {
                    let peak = frame.samples.into_iter().map(f32::abs).fold(0., f32::max);
                    (peak.min(1.) * 1000.).round() as u16
                })
            })
        })
    }
}

impl AudioCapture for Audio {
    fn microphones(&self) -> Result<Vec<Microphone>, AudioError> {
        self.driver.microphones()
    }

    fn select(&self, id: Option<&str>) -> Result<(), AudioError> {
        let Some(id) = id else {
            return self.driver.select(None);
        };
        let devices = self.microphones()?;
        if devices.iter().any(|mic| mic.id == id) {
            return self.driver.select(Some(id.to_owned()));
        }
        // Official versions saved names. Resolve only an unambiguous legacy choice.
        let mut matches = devices.iter().filter(|mic| mic.name == id);
        if let Some(mic) = matches.next()
            && matches.next().is_none()
        {
            return self.driver.select(Some(mic.id.clone()));
        }
        Err(AudioError::DeviceLost)
    }

    fn meter(&self) -> BoxStream<'static, Result<u16, AudioError>> {
        Box::pin(Meter(self.start(Source::Preview)))
    }

    fn capture(&self, _: SessionId) -> BoxStream<'static, Result<AudioFrame, AudioError>> {
        Box::pin(self.start(Source::Microphone))
    }
}

impl EchoReference for Audio {
    fn reference(&self, _: SessionId) -> BoxStream<'static, Result<AudioFrame, AudioError>> {
        Box::pin(self.start(Source::Reference))
    }
}

pub struct Output {
    consumed: Arc<AtomicU64>,
    queue: mpsc::Receiver<Vec<i16>>,
    chunk: std::vec::IntoIter<i16>,
    drained: Option<oneshot::Sender<()>>,
    phase: u64,
    current: Option<i16>,
    ending: bool,
}

impl Output {
    /// Adapt mono 16 kHz PCM to the native interleaved stream without blocking
    /// its callback. Carry fractional position across source and hardware buffers.
    pub fn fill<T: cpal::Sample + cpal::FromSample<i16>>(
        &mut self,
        rate: u32,
        channels: u16,
        data: &mut [T],
    ) {
        data.fill(T::EQUILIBRIUM);
        if self.ending {
            // The preceding buffer has been handed off to the device.
            if let Some(tx) = self.drained.take() {
                let _ = tx.send(());
            }
            return;
        }
        if channels == 0 || rate == 0 {
            return;
        }
        let rate = u64::from(rate);
        for frame in data.chunks_exact_mut(usize::from(channels)) {
            while self.current.is_none() || self.phase >= rate {
                if self.chunk.len() == 0 {
                    match self.queue.try_recv() {
                        Ok(chunk) => self.chunk = chunk.into_iter(),
                        Err(mpsc::TryRecvError::Empty) => return,
                        Err(mpsc::TryRecvError::Closed) => {
                            self.ending = true;
                            return;
                        }
                    }
                }
                if self.current.is_some() {
                    self.phase -= rate;
                }
                self.current = self.chunk.next();
                self.consumed.fetch_add(1, Ordering::Relaxed);
            }
            frame.fill(T::from_sample(self.current.unwrap()));
            self.phase += 16000;
        }
    }
}

struct Playback {
    consumed: Arc<AtomicU64>,
    cancel: AbortHandle,
    stream: Option<Lease>,
}

struct Playing<'a>(&'a Audio, OperationId);

impl Drop for Playing<'_> {
    fn drop(&mut self) {
        let stream = self.0.playing.lock().unwrap().remove(&self.1);
        drop(stream);
    }
}

impl AudioPlayback for Audio {
    fn position_ms(&self, operation: OperationId) -> Option<u64> {
        let playing = self.playing.lock().ok()?;
        let session = playing.get(&operation)?;
        session.stream.as_ref()?;
        Some(session.consumed.load(Ordering::Relaxed) / 16)
    }
    fn play(
        &self,
        operation: OperationId,
        mut audio: BoxStream<'static, Result<NormalizedPcm, AudioError>>,
    ) -> BoxFuture<'_, Result<(), AudioError>> {
        Box::pin(async move {
            let consumed = Arc::new(AtomicU64::new(0));
            let (handle, registration) = AbortHandle::new_pair();
            {
                use std::collections::hash_map::Entry;
                let mut playing = self.playing.lock().unwrap();
                let Entry::Vacant(entry) = playing.entry(operation) else {
                    return Err(AudioError::Interrupted);
                };
                entry.insert(Playback {
                    consumed: consumed.clone(),
                    cancel: handle,
                    stream: None,
                });
            }
            let _gate = Playing(self, operation);
            let (mut producer, queue) = mpsc::channel(8);
            let (drained, done) = oneshot::channel();
            let (fault, failed) = failure_channel();
            let output = Output {
                consumed,
                queue,
                drained: Some(drained),
                chunk: Vec::new().into_iter(),
                phase: 0,
                current: None,
                ending: false,
            };
            let stream = self.driver.play(output, fault)?;
            {
                let mut playing = self.playing.lock().unwrap();
                let active = playing.get_mut(&operation).unwrap();
                if active.cancel.is_aborted() {
                    return Err(AudioError::Interrupted);
                }
                active.stream = Some(stream);
            }
            let pump = async move {
                while let Some(chunk) = poll_fn(|cx| audio.as_mut().poll_next(cx)).await {
                    let pcm = chunk?.0;
                    if !pcm.is_empty() {
                        producer
                            .send(pcm)
                            .await
                            .map_err(|_| AudioError::Interrupted)?;
                    }
                }
                drop(producer);
                done.await.map_err(|_| AudioError::Interrupted)
            };
            let session = async {
                match select(failed, Box::pin(pump)).await {
                    Either::Left((err, _)) => Err(err.unwrap_or(AudioError::Interrupted)),
                    Either::Right((result, _)) => result,
                }
            };
            Abortable::new(session, registration)
                .await
                .unwrap_or(Err(AudioError::Interrupted))
        })
    }
    fn stop(&self, operation: OperationId) -> BoxFuture<'_, Result<(), AudioError>> {
        Box::pin(async move {
            // Stop native output even if the task pulling PCM is no longer polled.
            let stopped = self
                .playing
                .lock()
                .unwrap()
                .get_mut(&operation)
                .map(|active| (active.cancel.clone(), active.stream.take()));
            if let Some((handle, stream)) = stopped {
                handle.abort();
                drop(stream);
            }
            Ok(())
        })
    }
}
