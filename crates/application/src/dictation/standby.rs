//! Idle input has no route to a provider, archive or public transcript.
//! A wake endpoint starts a fresh input stream. Only an explicit local start
//! can transfer the prewarmed microphone and its bounded tail to a session.
use super::*;
use openless_domain_dictation::Normalizer;
use openless_providers_contract::{LocalModelError, WakeDetector};
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Tail {
    frames: VecDeque<AudioFrame>,
    samples: usize,
}
impl Tail {
    fn push(&mut self, frame: AudioFrame) -> ResultOf {
        let rate = frame.sample_rate.get();
        let channels = usize::from(frame.channels.get());
        if !(8000..=384000).contains(&rate)
            || !frame.samples.len().is_multiple_of(channels)
            || frame.samples.iter().any(|s| !s.is_finite())
        {
            return Err(Audio(AudioError::UnsupportedFormat));
        }
        if frame.discontinuity
            || self.frames.back().is_some_and(|last| {
                last.sequence.0.checked_add(1) != Some(frame.sequence.0)
                    || last.sample_rate != frame.sample_rate
                    || last.channels != frame.channels
            })
        {
            *self = Self::default();
        }
        if frame.samples.is_empty() || frame.discontinuity {
            return Ok(());
        }
        self.samples += frame.samples.len();
        self.frames.push_back(frame);
        let limit = rate as usize / 2 * channels;
        while self.samples > limit {
            let front = self.frames.front_mut().unwrap();
            let remove = (self.samples - limit).min(front.samples.len());
            self.samples -= remove;
            if remove == front.samples.len() {
                self.frames.pop_front();
            } else {
                front.timestamp.0 = front
                    .timestamp
                    .0
                    .saturating_add((remove / channels) as u64 * 1_000_000_000 / u64::from(rate));
                front.samples = front.samples.split_off(remove);
            }
        }
        Ok(())
    }
}
pub(super) struct Listener {
    detector: Box<dyn WakeDetector>,
    pcm: Normalizer,
}
type Response = Result<(Listener, Option<String>), LocalModelError>;
#[derive(Default)]
pub(super) enum Idle {
    #[default]
    Off,
    Warm(Tail),
    Ready(Listener),
    Busy(BoxFuture<'static, Response>),
    Blocked(StandbyState),
}
impl Idle {
    pub fn busy(&self) -> bool {
        matches!(self, Self::Busy(_))
    }
    pub async fn poll(&mut self) -> Response {
        match self {
            Self::Busy(work) => work.as_mut().await,
            _ => pending().await,
        }
    }
    pub fn frame(&mut self, frame: AudioFrame) -> ResultOf {
        if let Self::Warm(tail) = self {
            return tail.push(frame);
        }
        let Self::Ready(mut listener) = std::mem::take(self) else {
            return Err(InvalidInput);
        };
        let pcm = listener.pcm.push(frame).map_err(Audio)?;
        *self = Self::Busy(Box::pin(async move {
            let text = listener.detector.accept(pcm).await?;
            Ok((listener, text))
        }));
        Ok(())
    }
}
impl Speech {
    fn status(&self, value: StandbyState) {
        if self.core.events.read(|s| s.standby) != value {
            self.core
                .events
                .change(Feature::Dictation, |s| s.standby = value);
        }
    }
    pub(super) fn disarm(&mut self) {
        self.mic = None;
        self.source = None;
        self.reference = None;
        self.idle = Idle::Off;
        self.status(StandbyState::Disabled);
    }
    pub(super) fn pause(&mut self, paused: bool) -> ResultOf {
        if self.active.session.is_some() || self.active.settings.is_none() {
            return Err(InvalidInput);
        }
        self.disarm();
        self.suspended = false;
        self.paused = paused;
        self.arm();
        Ok(())
    }
    pub(super) fn arm(&mut self) {
        if self.active.session.is_some() || !self.earlier.is_empty() || *self.core.shutdown.borrow()
        {
            return;
        }
        let Some(settings) = &self.active.settings else {
            return;
        };
        if self.core.preferences.borrow().is_none() {
            return;
        }
        if !settings.capture.low_latency
            && (!settings.voice_activation || settings.capture.wake_phrase.is_none())
        {
            return self.status(StandbyState::Disabled);
        }
        if self.paused {
            return self.status(StandbyState::Paused);
        }
        if self.suspended {
            return self.status(StandbyState::Failed);
        }
        match self.idle {
            Idle::Off => {}
            Idle::Blocked(state) => return self.status(state),
            _ => return,
        }
        if settings.voice_activation && settings.capture.wake_phrase.is_some() {
            self.status(StandbyState::Starting);
            let local = self.core.ports.inference.local.clone();
            self.idle = Idle::Busy(Box::pin(async move {
                let detector = local.acquire_wake().await?;
                Ok((
                    Listener {
                        detector,
                        pcm: Normalizer::default(),
                    },
                    None,
                ))
            }));
        } else if settings.capture.low_latency {
            self.idle = Idle::Warm(Tail::default());
            self.idle_input(StandbyState::Prewarmed)
        } else {
            self.status(StandbyState::Disabled);
        }
    }
    fn idle_input(&mut self, status: StandbyState) {
        let Some(settings) = &self.active.settings else {
            return;
        };
        let mic = &self.core.ports.dictation.microphone;
        if let Err(error) = mic.select(settings.capture.microphone.as_deref()) {
            self.block_idle(Audio(error));
            return;
        }
        self.mic = Some(mic.capture(SessionId(self.core.id().0)));
        self.status(status);
    }
    pub(super) fn block_idle(&mut self, fault: OperationError) {
        self.mic = None;
        let state = if matches!(fault, OperationError::LocalModel(LocalModelError::NotFound)) {
            StandbyState::MissingModel
        } else {
            StandbyState::Failed
        };
        self.idle = Idle::Blocked(state);
        self.status(state);
        self.core.events.emit(EventPayload::OperationFailed {
            operation: self.core.id(),
            error: fault,
        });
    }
    pub(super) async fn detected(&mut self, result: Response) -> ResultOf {
        let (listener, text) = match result {
            Ok(endpoint) => endpoint,
            Err(error) => {
                self.block_idle(OperationError::LocalModel(error));
                return Ok(());
            }
        };
        if self.core.preferences.borrow().is_none() || *self.core.shutdown.borrow() {
            self.disarm();
            return Ok(());
        }
        if let Some(text) = text
            && let Some(phrase) = self
                .active
                .settings
                .as_ref()
                .and_then(|p| p.capture.wake_phrase.as_deref())
            && self.active.engine.wake(phrase, &text).map_err(error)?
        {
            self.disarm();
            self.begin(&Job::new(self.core.id()), Purpose::Deliver)
                .await?;
        } else {
            self.idle = Idle::Ready(listener);
            if self.mic.is_none() {
                self.idle_input(StandbyState::Listening)
            }
        }
        Ok(())
    }
    pub(super) fn transfer(&mut self, purpose: &Purpose, id: SessionId) -> VecDeque<AudioFrame> {
        self.status(StandbyState::Disabled);
        let mode = std::mem::take(&mut self.idle);
        match mode {
            Idle::Warm(tail)
                if matches!(purpose, Purpose::Deliver)
                    && !self.active.engine.activated_by_voice() =>
            {
                self.source = Some(id);
                if self
                    .active
                    .settings
                    .as_ref()
                    .is_some_and(|p| p.capture.echo_cancellation)
                {
                    self.reference = Some(self.core.ports.dictation.reference.reference(id))
                }
                return tail.frames;
            }
            Idle::Blocked(_) => self.idle = mode,
            _ => {}
        }
        self.mic = None;
        VecDeque::new()
    }
}
