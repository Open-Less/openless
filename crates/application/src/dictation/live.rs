//! Live transports pull normalized frames during recording. Keep the same
//! samples until completion so a failed route can be retried without replaying
//! the microphone or publishing a partial result as final.
use super::*;
use openless_domain_providers::{Route, Stage};
use openless_providers_contract::{ChannelTarget, RecognitionRequest};
use openless_values::NormalizedPcm;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::watch;

/// Slow handshakes read exactly the same retained window as a fallback route.
/// Notifications may coalesce. Samples never do.
struct Window {
    pcm: NormalizedPcm,
    closed: Option<MonotonicTick>,
}
pub(super) struct Live(watch::Sender<Window>);
struct Reader {
    window: watch::Receiver<Window>,
    eof: Arc<AtomicBool>,
    at: usize,
    sequence: u64,
}
impl Reader {
    async fn next(mut self) -> Option<(Result<AudioFrame, ProviderError>, Self)> {
        loop {
            let frame = {
                let window = self.window.borrow_and_update();
                let samples = &window.pcm.0;
                if self.at < samples.len() {
                    let end = samples.len().min(self.at + 1600);
                    let frame = AudioFrame {
                        sequence: SequenceNo(self.sequence),
                        timestamp: MonotonicTick(self.at as u64 * 62_500),
                        sample_rate: 16000.try_into().unwrap(),
                        channels: std::num::NonZeroU16::MIN,
                        discontinuity: false,
                        samples: samples[self.at..end]
                            .iter()
                            .map(|s| f32::from(*s) / 32768.)
                            .collect(),
                    };
                    self.at = end;
                    self.sequence += 1;
                    Some(frame)
                } else if window.closed.is_some() {
                    self.eof.store(true, Ordering::Release);
                    return None;
                } else {
                    None
                }
            };
            if let Some(frame) = frame {
                return Some((Ok(frame), self));
            }
            self.window.changed().await.ok()?;
        }
    }
}
pub(super) fn supported(config: &ProviderConfiguration, stable: bool) -> bool {
    !stable && Route::new(config,Stage::Recognize).is_ok_and(|route|{
        matches!(&route.current().target,ChannelTarget::Cloud(c) if c.supports_live() && !c.advanced.enable_nonstream)
    })
}
impl Processor {
    pub(super) fn pump_live(&mut self, processing: bool) -> ResultOf {
        let s = self.session.as_mut().ok_or(InvalidInput)?;
        if !s.live_route {
            return Ok(());
        }
        if self.live.is_none() && self.inference.is_none() && self.engine.has_unprocessed_audio() {
            let (window, mut finished) = watch::channel(Window {
                pcm: NormalizedPcm(vec![]),
                closed: None,
            });
            let eof = Arc::new(AtomicBool::new(false));
            let reader = Reader {
                window: finished.clone(),
                eof: eof.clone(),
                at: 0,
                sequence: 0,
            };
            let audio = crate::stream(futures_util::stream::unfold(reader, Reader::next));
            let sequence = self.engine.begin_live(s.id).map_err(error)?;
            let config = s.configuration.clone();
            let core = self.core.clone();
            let vocabulary = active_terms(&s.library, s.language.as_ref());
            let language = s.language.clone();
            let session = s.id;
            let segment = SequenceNo(s.rendered);
            let voice = s.voice.clone();
            let future = Box::pin(async move {
                let route = Route::new(&config, Stage::Recognize)?;
                let request = ProviderWork::Recognize(RecognitionRequest {
                    audio: RecognitionAudio::Live(audio),
                    language: language.clone(),
                    vocabulary: vocabulary.clone(),
                });
                let mut requested_stop = false;
                let mut progress = |text: String| {
                    let text = if let Some(commands) = &voice {
                        if !requested_stop && commands.finished(&text) && core.events.read(|v|{
                            matches!(v.dictation, DictationState::Listening { session:id, .. } if session==id)
                        }) {
                            requested_stop = true;
                            core.internal(Command::Dictation(DictationCommand::Stop(session)));
                        }
                        let Some(clean) = commands.consume(&text) else {
                            return;
                        };
                        clean
                    } else {
                        text
                    };
                    core.events.emit(EventPayload::Transcript(TranscriptUpdate {
                        session,
                        segment,
                        text,
                        is_final: false,
                    }))
                };
                let result = core
                    .attempt(route.current(), request, None, &mut progress)
                    .await;
                let failure = match result {
                    Ok(mut reply) if eof.load(Ordering::Acquire) => {
                        // A live connection is open while the user speaks.
                        // Measure completion latency from this window's end.
                        reply.stage.latency_ms = finished
                            .borrow()
                            .closed
                            .and_then(|at| {
                                core.ports.lifecycle.clock.monotonic().0.checked_sub(at.0)
                            })
                            .map(|ns| ns / 1_000_000);
                        return Ok(reply);
                    }
                    Ok(_) => ProviderError::ServiceUnavailable,
                    Err(error) => error,
                };
                let pcm = finished
                    .wait_for(|w| w.closed.is_some())
                    .await
                    .map_err(|_| ProviderError::Cancelled)?
                    .pcm
                    .clone();
                let work = ProviderWork::Recognize(RecognitionRequest {
                    audio: RecognitionAudio::Complete(pcm),
                    language,
                    vocabulary,
                });
                let current = core
                    .ports
                    .storage
                    .channels
                    .load()
                    .await
                    .map_err(|_| failure)?;
                let retry = route.retry(failure, current.revision).ok_or(failure)?;
                core.run_route(retry, work, None, None, progress).await
            });
            self.inference = Some(Inference {
                recognition: true,
                content_grant: None,
                sequence,
                future,
            });
            self.live = Some(Live(window));
        }
        if let Some(live) = self.live.take() {
            let already = live.0.borrow().pcm.0.len();
            let (samples, complete) = self.engine.live_samples(s.id, already).map_err(error)?;
            let closed = processing || complete;
            live.0.send_modify(|window| {
                window.pcm.0.extend(samples.0);
                window.closed = closed.then(|| self.core.ports.lifecycle.clock.monotonic());
            });
            if closed {
                s.entry.audio(&self.core, &live.0.borrow().pcm);
            } else {
                self.live = Some(live);
            }
        }
        Ok(())
    }
}
