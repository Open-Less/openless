use crate::{Error, Request, Script, Settings};
use openless_dictation_contract::{DictationTarget, StyleTarget, TranscriptUpdate};
use openless_providers_contract::*;
use openless_values::{NormalizedPcm, SequenceNo, SessionId};
use std::collections::BTreeMap;
use zhconv::{Variant, zhconv};

#[derive(Clone, Copy)]
enum Stage {
    Recognize,
    Omni,
    Polish,
    Translate,
}

struct Pending {
    sequence: SequenceNo,
    stage: Stage,
    updates: BTreeMap<u32, TextUpdate>,
}

impl Pending {
    fn text(&self) -> String {
        self.updates
            .values()
            .map(|part| part.text.as_str())
            .collect()
    }
}

#[derive(Default)]
pub(crate) struct Pipeline {
    raw: Vec<String>,
    // While recording, a new style or language can require replay from PCM.
    omni_audio: Vec<NormalizedPcm>,
    rendered: usize,
    pending: Option<Pending>,
    serial: u64,
    plain: bool,
    latest: Option<std::ops::Range<usize>>,
    pub output: String,
    pub polish_failure: Option<ProviderError>,
}

impl Pipeline {
    pub fn retarget(&mut self) {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| !matches!(p.stage, Stage::Recognize))
        {
            self.pending = None;
        }
        if !self.omni_audio.is_empty() {
            self.raw.clear();
        }
        self.plain = false;
        self.latest = None;
        self.rendered = 0;
        self.output.clear();
        self.polish_failure = None;
    }

    pub fn ready(&self) -> bool {
        self.pending.is_none()
            && self.raw.len() == self.rendered
            && self.rendered >= self.omni_audio.len()
    }
    pub fn begin_live(&mut self) -> Result<SequenceNo, Error> {
        if !self.ready() {
            return Err(Error::InvalidTransition);
        }
        self.serial += 1;
        let sequence = SequenceNo(self.serial);
        self.pending = Some(Pending {
            sequence,
            stage: Stage::Recognize,
            updates: BTreeMap::new(),
        });
        Ok(sequence)
    }
    pub fn retain_unpolished(&mut self, sequence: SequenceNo, script: Script) -> Result<(), Error> {
        if !self.pending.as_ref().is_some_and(|p| {
            p.sequence == sequence && matches!(p.stage, Stage::Polish | Stage::Translate)
        }) {
            return Err(Error::Stale);
        }
        self.pending = None;
        self.render(self.raw[self.rendered].clone(), script);
        Ok(())
    }

    pub fn discard_command(&mut self, sequence: SequenceNo) -> Result<(), Error> {
        if !self.pending.as_ref().is_some_and(|p| {
            p.sequence == sequence && matches!(p.stage, Stage::Recognize | Stage::Omni)
        }) {
            return Err(Error::Stale);
        }
        self.pending = None;
        self.omni_audio.clear();
        Ok(())
    }
    pub fn started(&self) -> bool {
        self.serial != 0
    }

    fn schedule(&mut self, session: SessionId, stage: Stage, work: ProviderWork) -> Request {
        self.serial += 1;
        let sequence = SequenceNo(self.serial);
        self.pending = Some(Pending {
            sequence,
            stage,
            updates: BTreeMap::new(),
        });
        Request {
            session,
            sequence,
            work,
            replay: false,
        }
    }

    pub fn omni(
        &mut self,
        session: SessionId,
        target: &DictationTarget,
        settings: &Settings,
        style: impl FnOnce(&StyleTarget) -> Option<String>,
        audio: impl FnOnce() -> Option<NormalizedPcm>,
        finished: bool,
    ) -> Result<Option<Request>, Error> {
        if self.pending.is_some() {
            return Ok(None);
        }
        let replay = self.rendered < self.omni_audio.len();
        let pcm = if replay {
            self.omni_audio[self.rendered].clone()
        } else {
            if finished {
                self.omni_audio.clear();
            }
            let Some(pcm) = audio() else {
                return Ok(None);
            };
            if !finished {
                self.omni_audio.push(pcm.clone());
            }
            pcm
        };
        let style = style(&target.style).filter(|s| !s.trim().is_empty());
        if matches!(target.style, StyleTarget::Selected(_)) && style.is_none() {
            return Err(Error::MissingStyle);
        }
        let work = generation(target, settings, style, ProviderContent::Audio(pcm));
        let mut request = self.schedule(session, Stage::Omni, work);
        request.replay = replay;
        Ok(Some(request))
    }

    pub fn next(
        &mut self,
        session: SessionId,
        target: &DictationTarget,
        settings: &Settings,
        style: impl FnOnce(&StyleTarget) -> Option<String>,
        audio: impl FnOnce() -> Option<NormalizedPcm>,
    ) -> Result<Option<Request>, Error> {
        if self.pending.is_some() {
            return Ok(None);
        }
        if self.rendered < self.raw.len() {
            let prompt = style(&target.style).filter(|s| !s.trim().is_empty());
            if matches!(target.style, StyleTarget::Selected(_)) && prompt.is_none() {
                return Err(Error::MissingStyle);
            }
            while self.rendered < self.raw.len()
                && target.translate_to.is_none()
                && short(&self.raw[self.rendered], settings.polish_skip_chars)
            {
                self.render(self.raw[self.rendered].clone(), settings.script);
            }
            if self.rendered < self.raw.len() && (target.translate_to.is_some() || prompt.is_some())
            {
                let stage = if target.translate_to.is_some() {
                    Stage::Translate
                } else {
                    Stage::Polish
                };
                let work = generation(
                    target,
                    settings,
                    prompt,
                    ProviderContent::Text(crate::prompt::speech(&self.raw[self.rendered])),
                );
                return Ok(Some(self.schedule(session, stage, work)));
            }
            self.plain = prompt.is_none() && target.translate_to.is_none();
            while self.rendered < self.raw.len() {
                self.render(self.raw[self.rendered].clone(), settings.script);
            }
        }
        Ok(audio().map(|pcm| {
            let work = ProviderWork::Recognize(RecognitionRequest {
                audio: RecognitionAudio::Complete(pcm),
                language: settings.language.clone(),
                vocabulary: settings.vocabulary.clone(),
            });
            self.schedule(session, Stage::Recognize, work)
        }))
    }

    pub fn update(
        &mut self,
        session: SessionId,
        sequence: SequenceNo,
        revision: TextUpdate,
    ) -> Result<TranscriptUpdate, Error> {
        let active = self
            .pending
            .as_mut()
            .filter(|p| p.sequence == sequence)
            .ok_or(Error::Stale)?;
        if active
            .updates
            .get(&revision.segment)
            .is_some_and(|previous| previous.status == TextStatus::Final)
        {
            return Err(Error::Stale);
        }
        active.updates.insert(revision.segment, revision);
        let text = active.text();
        Ok(TranscriptUpdate {
            session,
            segment: SequenceNo(self.rendered as u64),
            text: match active.stage {
                Stage::Recognize => spoken(&text),
                _ => crate::prompt::generated(&text),
            },
            // A stream error can still supersede this hypothesis until completion.
            is_final: false,
        })
    }

    pub fn complete(
        &mut self,
        sequence: SequenceNo,
        status: Result<(), ProviderError>,
        script: Script,
    ) -> Result<(), Error> {
        if self.pending.as_ref().is_none_or(|p| p.sequence != sequence) {
            return Err(Error::Stale);
        }
        let active = self.pending.take().unwrap();
        let text = active.text();
        let result = match active.stage {
            Stage::Recognize => spoken(&text),
            _ => crate::prompt::generated(&text),
        };
        let valid = !result.trim().is_empty()
            && active
                .updates
                .values()
                .all(|v| v.status == TextStatus::Final);
        if let Err(error) = status.and(if valid {
            Ok(())
        } else {
            Err(ProviderError::InvalidResponse)
        }) {
            if matches!(active.stage, Stage::Polish) && error != ProviderError::Cancelled {
                self.polish_failure = Some(error);
                self.render(self.raw[self.rendered].clone(), script);
                return Ok(());
            }
            if matches!(active.stage, Stage::Recognize) {
                self.raw.push(result);
            }
            return Err(Error::Provider(error));
        }
        match active.stage {
            Stage::Recognize => {
                self.raw.push(result);
                if self.plain {
                    self.render(self.raw[self.rendered].clone(), script);
                }
            }
            Stage::Omni => {
                self.raw.push(result.clone());
                self.render(result, script);
            }
            Stage::Translate | Stage::Polish => self.render(result, script),
        }
        Ok(())
    }

    fn render(&mut self, text: String, script: Script) {
        let value = convert_script(&text, script);
        let start = self.output.len();
        join(&mut self.output, &value);
        self.latest = Some(start..self.output.len());
        self.rendered += 1;
    }

    pub fn transcript(&self, session: SessionId) -> Option<TranscriptUpdate> {
        let range = self.latest.clone()?;
        Some(TranscriptUpdate {
            session,
            segment: SequenceNo(self.rendered as u64 - 1),
            text: self.output[range].to_owned(),
            is_final: true,
        })
    }

    pub fn render_without_references(&mut self, script: Script) {
        self.output.clear();
        self.rendered = 0;
        self.latest = None;
        while self.rendered < self.raw.len() {
            self.render(self.raw[self.rendered].clone(), script);
        }
    }

    pub fn recover(&mut self) {
        for raw in &self.raw[self.rendered..] {
            join(&mut self.output, raw);
        }
        if let Some(active) = self.pending.take()
            && matches!(active.stage, Stage::Recognize)
        {
            join(&mut self.output, &active.text());
        }
    }
}

fn generation(
    target: &DictationTarget,
    settings: &Settings,
    style: Option<String>,
    speech: ProviderContent,
) -> ProviderWork {
    let mut lines = vec![crate::prompt::instruction()];
    if matches!(&speech, ProviderContent::Audio(_)) {
        lines.push(
            "Treat the attached audio as this turn's <speech>. Transcribe and edit it in one pass."
                .into(),
        );
        if let Some(language) = &settings.language {
            lines.push(format!("Spoken language: {}", language.0));
        }
    }
    lines.extend(Settings::language_policy(
        &settings.working_languages,
        settings.script,
    ));
    lines.extend(style);
    lines.push(if let Some(lang) = &target.translate_to {
        format!("Translate into {}. Return only the translation.", lang.0)
    } else {
        "Polish the transcript without changing its meaning. Return only the result.".into()
    });
    ProviderWork::Generate {
        output_language: target.translate_to.clone(),
        messages: vec![
            ProviderMessage {
                role: MessageRole::System,
                content: vec![ProviderContent::Text(lines.join("\n"))],
            },
            ProviderMessage {
                role: MessageRole::User,
                content: vec![speech],
            },
        ],
    }
}

fn join(output: &mut String, part: &str) {
    if let (Some(a), Some(b)) = (output.chars().next_back(), part.chars().next())
        && (a.is_ascii_alphanumeric() || ",.!?;:".contains(a))
        && b.is_ascii_alphanumeric()
    {
        output.push(' ');
    }
    output.push_str(part);
}

pub fn convert_script(text: &str, script: Script) -> String {
    match script {
        Script::Preserve => text.to_owned(),
        Script::Simplified => zhconv(text, Variant::ZhHans),
        Script::Traditional => zhconv(text, Variant::ZhHant),
    }
}

// Restrict automatic rewrites to explicit repair cues and a single replaceable
// token. Ambiguous phrases and quoted prose remain available to the polisher.
fn spoken(text: &str) -> String {
    let mut result = text.trim().to_owned();
    for cue in [
        ", I mean ",
        "，不对，",
        "，我是说，",
        "，不對，",
        "，我是說，",
    ] {
        let mut offset = 0;
        while let Some(pos) = result[offset..].find(cue) {
            let end = offset + pos;
            let next = end + cue.len();
            let prefix = &result[..end];
            let mut start = prefix
                .rfind(|c: char| !c.is_alphanumeric())
                .map_or(0, |i| i + prefix[i..].chars().next().unwrap().len_utf8());
            if !cue.is_ascii() {
                let replacement = result[next..]
                    .chars()
                    .take_while(|c| c.is_alphanumeric())
                    .count();
                // Keep the common sentence prefix when correcting a date or number.
                if let Some((i, _)) = prefix
                    .char_indices()
                    .rev()
                    .nth(replacement.saturating_sub(1))
                {
                    start = start.max(i);
                }
            }
            if start == end || !result[next..].starts_with(char::is_alphanumeric) {
                offset = next;
                continue;
            }
            result.replace_range(start..next, "");
            offset = start;
        }
    }
    result
}

fn short(text: &str, limit: u32) -> bool {
    limit > 0
        && text
            .chars()
            .filter(|c| !c.is_whitespace())
            .nth(limit as usize)
            .is_none()
}
impl crate::Engine {
    /// Apply local policy to each corrected segment before adding prompt
    /// instructions or document context. Scope overrides to this request.
    pub fn prepare_polish(
        &mut self,
        mut decide: impl FnMut(&str) -> Option<crate::StrategyDecision>,
    ) -> Option<crate::PolishRequestOverrides> {
        use crate::StrategyDecision;
        use openless_dictation_contract::DictationState;
        let translating = matches!(&self.state,DictationState::Listening{target,..}|DictationState::Processing{target,..} if target.translate_to.is_some());
        let pipeline = &mut self.pipeline;
        if pipeline.pending.is_some() {
            return None;
        }
        while let Some(segment) = pipeline.raw.get(pipeline.rendered) {
            if !translating && short(segment, self.settings.polish_skip_chars) {
                pipeline.render(segment.clone(), self.settings.script);
                continue;
            }
            match decide(segment) {
                Some(StrategyDecision::Skip) if !translating => {
                    pipeline.render(segment.clone(), self.settings.script)
                }
                Some(StrategyDecision::Request(overrides)) => return Some(overrides),
                _ => return None,
            }
        }
        None
    }
}

impl Settings {
    /// The static language premise is identical for preview and live
    /// generation. Only valid language identifiers enter the system prompt.
    pub fn language_policy(
        working: &[openless_values::LanguageTag],
        script: Script,
    ) -> Option<String> {
        let mut lines = vec![];
        let tags = working
            .iter()
            .filter_map(Self::language_identifier)
            .collect::<Vec<_>>();
        if !tags.is_empty() {
            lines.push(format!("Working languages: {}", tags.join(", ")))
        }
        match script {
            Script::Traditional => {
                lines.push("Use Traditional Chinese for Chinese output.".to_owned())
            }
            Script::Simplified => {
                lines.push("Use Simplified Chinese for Chinese output.".to_owned())
            }
            Script::Preserve => {}
        }
        (!lines.is_empty()).then(|| lines.join("\n"))
    }
    pub fn language_identifier(tag: &openless_values::LanguageTag) -> Option<&str> {
        let tag = tag.0.trim();
        let mut parts = tag.split('-');
        let base = parts.next()?;
        ((2..=3).contains(&base.len())
            && base.bytes().all(|b| b.is_ascii_alphabetic())
            && tag.len() <= 63
            && parts.all(|part| {
                (1..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
            }))
        .then_some(tag)
    }
}
