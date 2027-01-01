//! Gemini Live wire messages and replaceable transcript snapshots.

use std::time::Duration;

use anyhow::{bail, Result};
use base64::Engine;
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

use super::GeminiLiveConfig;
use crate::asr::gemini::TranscriptionMode;

pub(super) fn setup(config: &GeminiLiveConfig) -> Message {
    let languages = config
        .languages
        .iter()
        .filter_map(|value| {
            crate::asr::gemini::language_code(value).map(|code| match code.as_str() {
                "zh" | "zh-CN" => "cmn-Hans-CN".to_owned(),
                "yue" | "zh-HK" => "yue-Hant-HK".to_owned(),
                _ => code,
            })
        })
        .collect::<Vec<_>>();
    let vocabulary = crate::asr::gemini::normalize_vocabulary(config.hotwords.clone());
    let mode = match config.mode {
        TranscriptionMode::Verbatim => "VERBATIM",
        TranscriptionMode::Smart => "SMART",
    };
    let model = match config.model.trim() {
        "" => super::MODEL,
        model => model,
    };
    Message::text(
        json!({"setup": {
            "model": format!("models/{model}"),
            "generationConfig": {"responseModalities": ["TEXT"]},
            "realtimeInputConfig": {"automaticActivityDetection": {"disabled": true}},
            "inputAudioTranscription": {
                "mode": mode, "languageCodes": languages, "customVocabulary": vocabulary
            }
        }})
        .to_string(),
    )
}

pub(super) fn audio(pcm: &[u8]) -> Message {
    Message::text(
        json!({"realtimeInput": {"audio": {
            "data": base64::engine::general_purpose::STANDARD.encode(pcm),
            "mimeType": "audio/pcm;rate=16000"
        }}})
        .to_string(),
    )
}

pub(super) fn activity(start: bool) -> Message {
    let field = if start {
        "activityStart"
    } else {
        "activityEnd"
    };
    Message::text(json!({"realtimeInput": {field: {}}}).to_string())
}

/// Google sends binary JSON; compatible gateways may send text JSON.
pub(super) fn decode(message: Message) -> Result<Option<Value>> {
    let value: Value = match message {
        Message::Text(text) => serde_json::from_str(&text),
        Message::Binary(bytes) => serde_json::from_slice(&bytes),
        Message::Close(_) => bail!("Gemini Live disconnected before transcription completed"),
        _ => return Ok(None),
    }
    .map_err(|_| anyhow::anyhow!("invalid Gemini Live server message"))?;
    if value.get("error").is_some() {
        let code = value["error"]["code"].as_u64().unwrap_or_default();
        bail!("Gemini Live rejected the transcription request (code {code})");
    }
    Ok(Some(value))
}

/// Protobuf JSON durations use seconds with an optional fractional part.
fn seconds(value: &Value) -> Option<Duration> {
    let seconds = value.as_str()?.strip_suffix('s')?.parse::<f64>().ok()?;
    Duration::try_from_secs_f64(seconds).ok()
}

pub(super) fn time_left(value: &Value) -> Option<Duration> {
    // Without a usable deadline, assume no time remains to drain this socket.
    value
        .get("goAway")
        .map(|warning| seconds(&warning["timeLeft"]).unwrap_or_default())
}

pub(super) fn audio_offset(value: &Value) -> Option<Duration> {
    seconds(&value["voiceActivity"]["audioOffset"])
}

#[derive(Default)]
pub(super) struct Transcript {
    completed: Vec<String>,
    interim: String,
    final_received: bool,
    generation_complete: bool,
    activity_ended: bool,
}

impl Transcript {
    /// A local end must be acknowledged after the last audio we sent.
    /// Keep final fragments, and never reset a provider-initiated end.
    pub(super) fn begin_finish(&mut self) {
        self.generation_complete = false;
    }

    /// Publish snapshots, replacing interim text and preserving repeated final phrases.
    pub(super) fn update(&mut self, value: &Value) -> Option<String> {
        let before = self.preview();
        let content = &value["serverContent"];
        if let Some(text) = content["interimInputTranscription"]["text"].as_str() {
            self.interim = text.to_owned();
        }
        if let Some(text) = content["inputTranscription"]["text"].as_str() {
            if !text.trim().is_empty() {
                self.completed.push(text.to_owned());
            }
            self.interim.clear();
            self.final_received = true;
        }
        self.generation_complete |= content["generationComplete"] == true;
        self.activity_ended |= value["voiceActivity"]["type"] == "ACTIVITY_END";
        let after = self.preview();
        (before != after).then_some(after)
    }

    fn preview(&self) -> String {
        let mut segments = self.completed.clone();
        if !self.interim.is_empty() {
            segments.push(self.interim.clone());
        }
        crate::asr::qwen_realtime::join_segments(&segments)
    }

    pub(super) fn can_finish(&self, silence: bool) -> bool {
        self.interim.is_empty()
            && ((self.final_received && (self.generation_complete || self.activity_ended))
                || (silence && self.activity_ended))
    }

    pub(super) fn final_text(&self) -> String {
        crate::asr::qwen_realtime::join_segments(&self.completed)
    }
}
