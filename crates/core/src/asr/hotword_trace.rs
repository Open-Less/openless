//! Short-lived, opt-in inspector for outgoing dictionary fields. Never store audio,
//! credentials, endpoints, arbitrary prompts, transcripts or a serialized request.
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use uuid::Uuid;

const MAX_REQUESTS: usize = 20;
const MAX_WORDS: usize = 100;
const MAX_CHARS: usize = 80;
const TTL: Duration = Duration::from_secs(300);

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub id: Uuid,
    pub provider: String,
    pub sent_at: i64,
    pub candidates: usize,
    pub fields: Vec<Field>,
}

#[derive(Clone, Serialize)]
pub struct Field {
    pub name: &'static str,
    pub count: usize,
    pub words: Vec<String>,
}

struct Capture {
    id: Uuid,
    started: Instant,
    rows: VecDeque<Request>,
}

type Inspector = Arc<Mutex<Option<Capture>>>;
static CAPTURE: LazyLock<Inspector> = LazyLock::new(Inspector::default);

/// A late read or cleanup from a previous settings panel must not affect a new capture.
pub fn control(action: &str, capture_id: &str) -> Result<Option<Vec<Request>>, String> {
    inspect(&CAPTURE, action, capture_id)
}

fn inspect(
    inspector: &Inspector,
    action: &str,
    capture_id: &str,
) -> Result<Option<Vec<Request>>, String> {
    let id = Uuid::parse_str(capture_id).map_err(|_| "invalid hotword capture id")?;
    let mut active = inspector.lock();
    match action {
        "start" => {
            *active = Some(Capture {
                id,
                started: Instant::now(),
                rows: VecDeque::new(),
            });
            Ok(Some(Vec::new()))
        }
        "read" => Ok(current(&mut active)
            .filter(|c| c.id == id)
            .map(|c| c.rows.iter().cloned().collect())),
        "stop" => {
            if active.as_ref().is_some_and(|c| c.id == id) {
                *active = None;
            }
            Ok(None)
        }
        _ => Err("invalid hotword capture operation".into()),
    }
}

fn current(active: &mut Option<Capture>) -> Option<&mut Capture> {
    if active.as_ref().is_some_and(|c| c.started.elapsed() >= TTL) {
        *active = None;
    }
    active.as_mut()
}

/// Owned by one provider instance. Multipart chunks and language retries reuse it.
pub(crate) struct Reporter {
    capture_id: Uuid,
    inspector: Inspector,
    request: Mutex<Option<Request>>,
}

impl Reporter {
    pub(crate) fn new(provider: &str, candidates: usize) -> Option<Self> {
        Self::for_inspector(&CAPTURE, provider, candidates)
    }

    fn for_inspector(inspector: &Inspector, provider: &str, candidates: usize) -> Option<Self> {
        let capture_id = current(&mut inspector.lock())?.id;
        Some(Self {
            capture_id,
            inspector: Arc::clone(inspector),
            request: Mutex::new(Some(Request {
                id: Uuid::new_v4(),
                provider: provider.to_owned(),
                candidates,
                sent_at: 0,
                fields: Vec::new(),
            })),
        })
    }

    pub(crate) fn field<'a>(&self, name: &'static str, values: impl Iterator<Item = &'a str>) {
        let mut slot = self.request.lock();
        let Some(row) = slot.as_mut() else { return };
        if row.fields.iter().any(|f| f.name == name) {
            return;
        }
        let mut field = Field {
            name,
            count: 0,
            words: Vec::new(),
        };
        for word in values {
            field.count += 1;
            if field.words.len() < MAX_WORDS {
                let mut chars = word.chars();
                let mut shown: String = chars.by_ref().take(MAX_CHARS).collect();
                if chars.next().is_some() {
                    shown.push('…');
                }
                field.words.push(shown);
            }
        }
        if field.count != 0 {
            row.fields.push(field);
        }
    }

    pub(crate) fn dictionary_prompt(&self, phrases: &[String], prompt: &str) {
        // A phrase can contain a comma. Use the exact same budget and separator as the
        // encoder, and suppress the entire field if any extra context was appended.
        let selected = crate::dictation_context::asr_prompt_phrases(phrases);
        if !selected.is_empty() && format!("{}.", selected.join(", ")) == prompt {
            self.field("prompt", selected.into_iter());
        }
    }

    pub(crate) fn volcengine(&self, payload: &serde_json::Value) {
        if let Some(context) = payload["request"]["context"]
            .as_str()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
        {
            if let Some(words) = context["hotwords"].as_array() {
                self.field(
                    "request.context.hotwords",
                    words.iter().filter_map(|w| w["word"].as_str()),
                );
            }
        }
    }

    // Publish only after a successful socket write or an HTTP response. Delivery
    // does not imply the remote service honored any of these hints.
    pub(crate) fn sent(&self) {
        let Some(mut row) = self.request.lock().take() else {
            return;
        };
        let mut active = self.inspector.lock();
        if let Some(capture) = current(&mut active).filter(|c| c.id == self.capture_id) {
            row.sent_at = jiff::Timestamp::now().as_millisecond();
            capture.rows.push_front(row);
            capture.rows.truncate(MAX_REQUESTS);
        }
    }
}

#[cfg(test)]
pub(crate) fn fixture(provider: &str, count: usize) -> (Reporter, impl Fn() -> Vec<Request>) {
    let slot = Inspector::default();
    let id = Uuid::new_v4().to_string();
    inspect(&slot, "start", &id).unwrap();
    (
        Reporter::for_inspector(&slot, provider, count).unwrap(),
        move || inspect(&slot, "read", &id).unwrap().unwrap(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sent_dictionary_fields_reach_the_active_inspector() {
        let slot = Inspector::default();
        let control = |action: &str, id: &str| inspect(&slot, action, id);
        let id = Uuid::new_v4().to_string();
        control("start", &id).unwrap();
        let phrases = vec!["a".repeat(241), "A, B".into(), "橘猫".into()];
        let failed = Reporter::for_inspector(&slot, "whisper", 3).unwrap();
        failed.dictionary_prompt(&phrases, "A, B, 橘猫.");
        assert!(control("read", &id).unwrap().unwrap().is_empty());
        let report = Reporter::for_inspector(&slot, "whisper", 3).unwrap();
        report.dictionary_prompt(&phrases, "private window context");
        report.dictionary_prompt(&phrases, "A, B, 橘猫.");
        report.sent();
        report.sent();
        let rows = control("read", &id).unwrap().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].fields.len(), 1);
        assert_eq!(rows[0].fields[0].words, ["A, B", "橘猫"]);
        let other = Uuid::new_v4().to_string();
        control("start", &other).unwrap();
        control("stop", &id).unwrap();
        failed.sent();
        assert!(control("read", &other).unwrap().unwrap().is_empty());
        for i in 0..21 {
            let item = Reporter::for_inspector(&slot, "whisper", i).unwrap();
            let long = "中".repeat(300);
            item.field("keywords[]", std::iter::repeat_n(long.as_str(), 101));
            item.sent();
        }
        let rows = control("read", &other).unwrap().unwrap();
        assert_eq!(rows.len(), 20);
        assert_eq!(rows[0].candidates, 20);
        assert_eq!(rows[0].fields[0].count, 101);
        assert_eq!(rows[0].fields[0].words.len(), 100);
        assert_eq!(rows[0].fields[0].words[0].chars().count(), 81);
        slot.lock().as_mut().unwrap().started = Instant::now() - TTL;
        assert!(control("read", &other).unwrap().is_none());
        assert!(Reporter::for_inspector(&slot, "whisper", 0).is_none());
    }
}
