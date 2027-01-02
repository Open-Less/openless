use crate::{Error, Request, Script, Settings};
use openless_dictation_contract::{DictationTarget, StyleTarget, TranscriptUpdate};
use openless_providers_contract::*;
use openless_values::{NormalizedPcm, SequenceNo, SessionId};
use std::collections::BTreeMap;
use zhconv::{Variant, zhconv};

#[derive(Clone, Copy)]
enum Stage {
    Recognize,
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
        self.plain = false;
        self.latest = None;
        self.rendered = 0;
        self.output.clear();
        self.polish_failure = None;
    }

    pub fn ready(&self) -> bool {
        self.pending.is_none() && self.raw.len() == self.rendered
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
        }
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
            if target.translate_to.is_some() || prompt.is_some() {
                let (stage, mut instruction) = if let Some(lang) = &target.translate_to {
                    (
                        Stage::Translate,
                        format!("Translate into {}. Return only the translation.", lang.0),
                    )
                } else {
                    (
                        Stage::Polish,
                        String::from(
                            "Polish the transcript without changing its meaning. Return only the result.",
                        ),
                    )
                };
                if let Some(style) = prompt {
                    instruction.push('\n');
                    instruction.push_str(&style);
                }
                let message = |role, text| ProviderMessage {
                    role,
                    content: vec![ProviderContent::Text(text)],
                };
                let work = ProviderWork::Generate {
                    output_language: target.translate_to.clone(),
                    messages: vec![
                        message(MessageRole::System, instruction),
                        message(MessageRole::User, self.raw[self.rendered].clone()),
                    ],
                };
                return Ok(Some(self.schedule(session, stage, work)));
            }
            self.plain = true;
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
                _ => generated(&text).to_owned(),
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
            _ => generated(&text).to_owned(),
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
            Stage::Translate | Stage::Polish => self.render(result, script),
        }
        Ok(())
    }

    fn render(&mut self, text: String, script: Script) {
        let value = match script {
            Script::Preserve => text,
            Script::Simplified => zhconv(&text, Variant::ZhHans),
            Script::Traditional => zhconv(&text, Variant::ZhHant),
        };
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

fn join(output: &mut String, part: &str) {
    if let (Some(a), Some(b)) = (output.chars().next_back(), part.chars().next())
        && (a.is_ascii_alphanumeric() || ",.!?;:".contains(a))
        && b.is_ascii_alphanumeric()
    {
        output.push(' ');
    }
    output.push_str(part);
}

fn generated(mut text: &str) -> &str {
    text = text.trim();
    if text.starts_with("<think>") {
        let Some((_, after)) = text.split_once("</think>") else {
            return "";
        };
        text = after.trim();
    }
    for (open, close) in [
        ("<translation>", "</translation>"),
        ("<text>", "</text>"),
        ("<result>", "</result>"),
    ] {
        if let Some(inner) = text.strip_prefix(open).and_then(|s| s.strip_suffix(close)) {
            return inner.trim();
        }
    }
    text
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
