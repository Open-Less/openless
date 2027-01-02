//! Drive one engine per input source. The application pumps capture, hotkey and
//! reference streams, dispatches each provider request through its channel policy,
//! and feeds revisions and completion back with the original request identity.
//! Event timestamps and audio sample counts are the only clocks.
mod audio;
mod dsp;
mod voice;
pub use voice::VoiceCommands;
mod delivery;
pub use delivery::CaretHandoff;
mod keys;
mod materials;
pub use materials::Materials;
mod pipeline;
pub mod prompt;
pub use pipeline::convert_script;
mod strategy;
pub use audio::{Normalizer, wav};
use keys::Action;
pub use keys::GestureRecognizer;
use openless_dictation_contract::*;
use openless_providers_contract::*;
use openless_values::*;
pub use strategy::{PolishRequestOverrides, StrategyDecision, StrategyInput, evaluate_strategy};

pub use openless_dictation_contract::Script;

#[derive(Clone, Default)]
pub struct Settings {
    pub shortcut: Option<Shortcut>,
    pub target: Option<DictationTarget>,
    pub quick_translate: Option<(LanguageTag, u8)>,
    pub silence_ms: Option<u32>,
    pub segment_seconds: Option<u16>,
    pub stable_transcription: bool,
    pub echo_cancellation: bool,
    pub noise_reduction: bool,
    pub dsp: DspSettings,
    pub polish_skip_chars: u32,
    pub working_languages: Vec<LanguageTag>,
    pub script: Script,
    pub language: Option<LanguageTag>,
    pub vocabulary: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidSettings,
    InvalidTransition,
    Stale,
    Audio(AudioError),
    Provider(ProviderError),
    NoSpeech,
    MissingStyle,
    InvalidContinuation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Cancelled,
    Failed(Error),
    Delivered,
    Copied,
    Undelivered,
}

pub struct Request {
    pub session: SessionId,
    pub sequence: SequenceNo,
    pub work: ProviderWork,
    /// A retargeted Omni segment reuses audio already in history.
    pub(crate) replay: bool,
}

impl Request {
    /// Only newly captured samples contribute to duration and retained audio.
    pub fn captured_audio(&self) -> Option<&NormalizedPcm> {
        if self.replay {
            return None;
        }
        match &self.work {
            ProviderWork::Recognize(RecognitionRequest {
                audio: RecognitionAudio::Complete(pcm),
                ..
            }) => Some(pcm),
            ProviderWork::Generate { messages, .. } => {
                messages.iter().flat_map(|m| &m.content).find_map(|part| {
                    if let ProviderContent::Audio(pcm) = part {
                        Some(pcm)
                    } else {
                        None
                    }
                })
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Host(HostError),
    TargetChanged,
    Refused,
    UnsafeTerminal,
    MissingTarget,
    MissingContinuation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flush {
    Deferred,
    Inserted(EditReceipt),
    Finished(EditReceipt),
    Copied(Reason),
    CopyFailed(Reason, HostError),
    Uncertain,
}

pub struct Destination<'a> {
    pub document: &'a dyn HostDocument,
    pub context: &'a dyn ForegroundContext,
    pub delivery: &'a dyn TextDelivery,
    pub clipboard: &'a dyn Clipboard,
}

pub struct Engine {
    settings: Settings,
    state: DictationState,
    end: Option<End>,
    session: SessionId,
    activation: Option<Activation>,
    voice: bool,
    keys: keys::Keys,
    capture: audio::Capture,
    pipeline: pipeline::Pipeline,
    delivery: delivery::Delivery,
}

pub fn valid_language(tag: &LanguageTag) -> bool {
    let mut parts = tag.0.split('-');
    tag.0.len() <= 63
        && parts
            .next()
            .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphabetic()))
        && parts.all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric()))
}

fn valid_target(t: &DictationTarget) -> bool {
    t.translate_to.as_ref().is_none_or(valid_language)
}

impl Engine {
    pub fn new(settings: Settings) -> Result<Self, Error> {
        if settings.shortcut.as_ref().is_some_and(|s| !keys::valid(s))
            || settings.target.as_ref().is_some_and(|t| !valid_target(t))
            || settings
                .quick_translate
                .as_ref()
                .is_some_and(|(lang, taps)| !valid_language(lang) || *taps == 0)
            || settings
                .language
                .as_ref()
                .is_some_and(|l| !valid_language(l))
            || matches!(settings.segment_seconds, Some(0 | 61..))
            || !dsp::validate(&settings.dsp)
            || settings.silence_ms == Some(0)
        {
            return Err(Error::InvalidSettings);
        }
        Ok(Self {
            settings,
            state: DictationState::Idle,
            end: None,
            session: SessionId(0),
            activation: None,
            voice: false,
            keys: keys::Keys::default(),
            capture: audio::Capture::default(),
            pipeline: pipeline::Pipeline::default(),
            delivery: delivery::Delivery::default(),
        })
    }
    /// Continue the session sequence without sharing audio, processing or
    /// delivery authority with the previous recording.
    pub fn successor(&self) -> Result<Self, Error> {
        if !matches!(self.state, DictationState::Processing { .. }) {
            return Err(Error::InvalidTransition);
        }
        let mut next = Self::new(self.settings.clone())?;
        next.session = self.session;
        next.voice = self.voice;
        Ok(next)
    }

    pub fn configure(&mut self, settings: Settings) -> Result<(), Error> {
        if self.activation.is_some() {
            return Err(Error::InvalidTransition);
        }
        let updated = Self::new(settings)?;
        if self.settings.shortcut != updated.settings.shortcut {
            self.keys = keys::Keys::default();
        }
        self.capture = audio::Capture::default();
        self.settings = updated.settings;
        Ok(())
    }

    pub fn state(&self) -> &DictationState {
        &self.state
    }
    pub fn end(&self) -> Option<End> {
        self.end
    }

    fn default_target(&self) -> DictationTarget {
        self.settings.target.clone().unwrap_or(DictationTarget {
            style: StyleTarget::Automatic,
            translate_to: None,
        })
    }
    fn check(&self, session: SessionId) -> Result<(), Error> {
        if self.activation.is_none() || self.session != session {
            Err(Error::Stale)
        } else {
            Ok(())
        }
    }
    fn start(
        &mut self,
        activation: Activation,
        target: DictationTarget,
        verified: bool,
    ) -> Result<(), Error> {
        if self.activation.is_some()
            || (activation == Activation::Voice && (!self.voice || !verified))
        {
            return Err(Error::InvalidTransition);
        }
        if !valid_target(&target) {
            return Err(Error::InvalidSettings);
        }
        self.session = SessionId(
            self.session
                .0
                .checked_add(1)
                .ok_or(Error::InvalidTransition)?,
        );
        self.end = None;
        self.activation = Some(activation);
        self.keys.reset_shift();
        self.capture = audio::Capture::default();
        self.pipeline = pipeline::Pipeline::default();
        self.delivery = delivery::Delivery::default();
        self.state = DictationState::Listening {
            session: self.session,
            target,
            level_per_mille: self.capture.level,
        };
        Ok(())
    }

    fn terminate(&mut self, end: End) {
        self.activation = None;
        self.keys.reset_shift();
        self.end = Some(end);
        self.capture = audio::Capture::default();
        if matches!(end, End::Failed(_) | End::Cancelled) {
            self.state = DictationState::Idle;
        }
        match end {
            End::Undelivered | End::Failed(_) => self.pipeline.recover(),
            End::Cancelled => {
                self.pipeline = pipeline::Pipeline::default();
                self.delivery = delivery::Delivery::default();
            }
            _ => {}
        }
    }

    pub fn command(&mut self, cmd: DictationCommand) -> Result<(), Error> {
        match cmd {
            // The application owns preview streams. They cannot drive dictation.
            DictationCommand::MonitorMicrophone => return Err(Error::InvalidTransition),
            DictationCommand::StartNote => {
                return self.start(
                    Activation::Manual,
                    DictationTarget {
                        style: StyleTarget::SkipAutomatic,
                        translate_to: None,
                    },
                    false,
                );
            }
            DictationCommand::SetShortcut(s) => {
                if !keys::valid(&s) {
                    return Err(Error::InvalidSettings);
                }
                if self.activation == Some(Activation::Shortcut(Gesture::Hold)) {
                    return Err(Error::InvalidTransition);
                }
                self.settings.shortcut = Some(s);
                self.keys = keys::Keys::default();
            }
            DictationCommand::SetVoiceActivation(enabled) => self.voice = enabled,
            DictationCommand::SetStandby(_) => return Err(Error::InvalidTransition),
            DictationCommand::Start { activation, target } => {
                return self.start(activation, target, false);
            }
            DictationCommand::Retarget { session, target } => {
                self.check(session)?;
                if !valid_target(&target) {
                    return Err(Error::InvalidSettings);
                }
                let DictationState::Listening {
                    target: current, ..
                } = &mut self.state
                else {
                    return Err(Error::InvalidTransition);
                };
                if *current != target {
                    *current = target;
                    self.keys.reset_shift();
                    self.pipeline.retarget();
                }
            }
            DictationCommand::Stop(session) => {
                self.check(session)?;
                let DictationState::Listening { target, .. } = &self.state else {
                    return Err(Error::InvalidTransition);
                };
                self.capture.finish();
                if self.capture.empty() && !self.pipeline.started() {
                    self.terminate(End::Cancelled);
                } else {
                    self.state = DictationState::Processing {
                        session,
                        target: target.clone(),
                    };
                }
            }
            DictationCommand::Cancel(session) => {
                self.check(session)?;
                if self.committed() || matches!(self.state, DictationState::Delivering { .. }) {
                    return Err(Error::InvalidTransition);
                }
                self.terminate(End::Cancelled);
            }
        }
        Ok(())
    }

    pub fn key(&mut self, event: KeyEvent) -> Result<(), Error> {
        self.bound_key(event, None, false)
    }

    /// Every physical edge updates the held set, including shortcuts handled
    /// by the host. Only the chord owning a hold may accompany a Shift tap.
    pub fn bound_key(
        &mut self,
        event: KeyEvent,
        owner: Option<&Shortcut>,
        consumed: bool,
    ) -> Result<(), Error> {
        let recording = matches!(self.state, DictationState::Listening { .. });
        let quick = self
            .settings
            .quick_translate
            .as_ref()
            .filter(|_| recording && !consumed)
            .map(|(_, count)| (*count, owner));
        let Some(action) = self
            .keys
            .event(event, self.settings.shortcut.as_ref(), quick)
        else {
            return Ok(());
        };
        match action {
            Action::Cancel if self.activation.is_some() => {
                self.command(DictationCommand::Cancel(self.session))
            }
            Action::ReleaseHold
                if recording && self.activation == Some(Activation::Shortcut(Gesture::Hold)) =>
            {
                self.command(DictationCommand::Stop(self.session))
            }
            Action::Toggle(_) if recording => self.command(DictationCommand::Stop(self.session)),
            Action::StartHold if self.activation.is_none() => self.start(
                Activation::Shortcut(Gesture::Hold),
                self.default_target(),
                false,
            ),
            Action::Toggle(g) if self.activation.is_none() => {
                self.start(Activation::Shortcut(g), self.default_target(), false)
            }
            Action::Translate => {
                if let DictationState::Listening { mut target, .. } = self.state.clone() {
                    let lang = self
                        .settings
                        .quick_translate
                        .as_ref()
                        .map(|(l, _)| l.clone());
                    target.translate_to = if target.translate_to == lang {
                        None
                    } else {
                        lang
                    };
                    self.command(DictationCommand::Retarget {
                        session: self.session,
                        target,
                    })?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// A completed on-device utterance is the only automatic start authority.
    /// Standby PCM never enters this engine.
    pub fn wake(&mut self, phrase: &str, utterance: &str) -> Result<bool, Error> {
        if !VoiceCommands::matches_wake(phrase, utterance)? {
            return Ok(false);
        }
        self.start(Activation::Voice, self.default_target(), true)?;
        Ok(true)
    }
    pub fn eligible_for_materials(&self) -> bool {
        matches!(
            self.activation,
            Some(
                Activation::Manual
                    | Activation::Voice
                    | Activation::Shortcut(Gesture::Hold | Gesture::Toggle)
            )
        ) && self.scene().is_some()
    }
    pub fn toggle_session(&self) -> bool {
        matches!(self.state, DictationState::Listening { .. })
            && self.activation == Some(Activation::Shortcut(Gesture::Toggle))
    }
    pub fn input_session(&self) -> Option<SessionId> {
        matches!(self.state, DictationState::Listening { .. }).then_some(self.session)
    }
    pub fn reference(&mut self, session: SessionId, frame: AudioFrame) -> Result<(), Error> {
        if Some(session) != self.input_session() {
            return Err(Error::Stale);
        }
        if self.settings.echo_cancellation {
            self.capture.reference(frame).map_err(Error::Audio)?
        }
        Ok(())
    }
    pub fn audio(&mut self, session: SessionId, frame: AudioFrame) -> Result<(), Error> {
        self.audio_with(session, frame, None, false)
    }
    pub fn activated_by_voice(&self) -> bool {
        self.activation == Some(Activation::Voice)
    }
    pub fn audio_with(
        &mut self,
        session: SessionId,
        frame: AudioFrame,
        host: Option<&dyn CaptureEffects>,
        archive: bool,
    ) -> Result<(), Error> {
        if Some(session) != self.input_session() {
            return Err(Error::Stale);
        }
        let voice = self.activation == Some(Activation::Voice);
        if let Err(error) = self.capture.push(
            frame,
            &self.settings,
            voice,
            host.map(|h| (session, h, archive)),
        ) {
            self.capture_failed(session, error)?;
            return Err(Error::Audio(error));
        }
        if let DictationState::Listening {
            level_per_mille, ..
        } = &mut self.state
        {
            *level_per_mille = self.capture.level;
        }
        if self.capture.cancel {
            self.terminate(End::Cancelled);
        } else if self.capture.stop {
            self.command(DictationCommand::Stop(session))?;
        }
        Ok(())
    }

    /// Pull after each frame, stop or completion. Resolve style against the active
    /// session, including bypass of automatic routing. One stream runs at a time.
    pub fn has_unprocessed_audio(&self) -> bool {
        !self.capture.empty() && self.pipeline.ready()
    }
    pub fn begin_live(&mut self, id: SessionId) -> Result<SequenceNo, Error> {
        self.check(id)?;
        self.pipeline.begin_live()
    }
    pub fn live_samples(
        &mut self,
        id: SessionId,
        already: usize,
    ) -> Result<(NormalizedPcm, bool), Error> {
        self.check(id)?;
        let translating = matches!(&self.state,DictationState::Listening{target,..}|DictationState::Processing{target,..} if target.translate_to.is_some());
        let seconds = self
            .settings
            .segment_seconds
            .unwrap_or(if translating { 5 } else { 60 });
        Ok(self.capture.window(
            (usize::from(seconds) * audio::RATE).saturating_sub(already),
            translating,
        ))
    }
    pub fn render_live(
        &mut self,
        style: impl FnOnce(&StyleTarget) -> Option<String>,
    ) -> Result<Option<Request>, Error> {
        let target = match &self.state {
            DictationState::Processing { target, .. }
            | DictationState::Listening { target, .. } => target,
            _ => return Err(Error::InvalidTransition),
        };
        self.pipeline
            .next(self.session, target, &self.settings, style, || None)
    }
    pub fn next_request(
        &mut self,
        style: impl FnOnce(&StyleTarget) -> Option<String>,
    ) -> Result<Option<Request>, Error> {
        self.next_request_for(Pipeline::Traditional, style)
    }

    pub fn next_request_for(
        &mut self,
        mode: Pipeline,
        style: impl FnOnce(&StyleTarget) -> Option<String>,
    ) -> Result<Option<Request>, Error> {
        let (target, finished) = match &self.state {
            DictationState::Listening { target, .. } => (target, false),
            DictationState::Processing { target, .. } => (target, true),
            _ => return Err(Error::InvalidTransition),
        };
        let translating = target.translate_to.is_some();
        let seconds = self
            .settings
            .segment_seconds
            .unwrap_or(if translating { 5 } else { 60 });
        let audio = || {
            if self.settings.stable_transcription {
                if !finished || self.capture.empty() {
                    None
                } else {
                    Some(self.capture.drain())
                }
            } else {
                self.capture.take(seconds, finished, translating)
            }
        };
        if mode == Pipeline::Multimodal {
            self.pipeline
                .omni(self.session, target, &self.settings, style, audio, finished)
        } else {
            self.pipeline
                .next(self.session, target, &self.settings, style, audio)
        }
    }

    pub fn update(
        &mut self,
        session: SessionId,
        sequence: SequenceNo,
        revision: TextUpdate,
    ) -> Result<TranscriptUpdate, Error> {
        self.check(session)?;
        self.pipeline.update(session, sequence, revision)
    }

    /// A standalone finish command ends input without becoming a transcript
    /// segment or cancelling the words rendered in previous windows.
    pub fn finish_command(
        &mut self,
        session: SessionId,
        sequence: SequenceNo,
    ) -> Result<(), Error> {
        self.check(session)?;
        if !self.activated_by_voice() {
            return Err(Error::InvalidTransition);
        }
        self.pipeline.discard_command(sequence)?;
        self.capture = audio::Capture::default();
        if self.pipeline.output.is_empty() {
            self.terminate(End::Cancelled);
            return Err(Error::Provider(ProviderError::Cancelled));
        }
        if matches!(self.state, DictationState::Listening { .. }) {
            self.command(DictationCommand::Stop(session))?;
        }
        Ok(())
    }
    /// When document permission expires during generation the recognized
    /// words are still the user's own audio. Discard the contextual request.
    pub fn retain_unpolished(
        &mut self,
        session: SessionId,
        sequence: SequenceNo,
    ) -> Result<(), Error> {
        self.check(session)?;
        self.pipeline
            .retain_unpolished(sequence, self.settings.script)
    }
    pub fn complete(
        &mut self,
        session: SessionId,
        sequence: SequenceNo,
        status: Result<(), ProviderError>,
    ) -> Result<(), Error> {
        self.check(session)?;
        let result = self
            .pipeline
            .complete(sequence, status, self.settings.script);
        if let Err(error @ Error::Provider(cause)) = result {
            self.terminate(if cause == ProviderError::Cancelled && !self.committed() {
                End::Cancelled
            } else {
                End::Failed(error)
            });
        }
        result
    }

    pub fn text(&self) -> &str {
        &self.pipeline.output
    }
    pub fn polish_failure(&self) -> Option<ProviderError> {
        self.pipeline.polish_failure
    }
    pub fn remaining(&self) -> &str {
        &self.pipeline.output[self.delivery.written..]
    }

    /// Read the latest committed segment after pulling work. Provisional
    /// revisions from update() are superseded by this segment's final value.
    pub fn transcript(&self) -> Option<TranscriptUpdate> {
        self.pipeline.transcript(self.session)
    }

    pub fn capture_failed(&mut self, session: SessionId, error: AudioError) -> Result<(), Error> {
        if Some(session) != self.input_session() {
            return Err(Error::Stale);
        }
        self.terminate(End::Failed(Error::Audio(error)));
        Ok(())
    }
}
