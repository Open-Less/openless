//! A bounded, in-memory reply history. A new connection can retrieve a result
//! only for its own device, using the separate key from the original start.
use super::*;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use uuid::Uuid;
use zeroize::Zeroizing;

struct Record {
    source: RemoteSession,
    token: Uuid,
    key: Uuid,
    created: Instant,
    outcome: Outcome,
}
enum Outcome {
    Recording,
    Pending,
    Completed(Zeroizing<String>),
    Failed,
}

#[derive(Default)]
pub(super) struct Recovery(VecDeque<Record>);

impl Recovery {
    pub fn begin(&mut self, source: RemoteSession, token: Uuid) -> Uuid {
        let key = Uuid::new_v4();
        self.0.push_front(Record {
            source,
            token,
            key,
            created: Instant::now(),
            outcome: Outcome::Recording,
        });
        self.0.truncate(64);
        key
    }

    pub fn stop(&mut self, source: RemoteSession) -> Option<()> {
        self.0.iter_mut().find(|r| r.source == source)?.outcome = Outcome::Pending;
        Some(())
    }

    pub fn disconnect(&mut self, peer: DeviceId) {
        self.0
            .retain(|r| r.source.peer != peer || !matches!(r.outcome, Outcome::Recording));
    }

    pub fn revoke(&mut self, peer: DeviceId) {
        self.0.retain(|r| r.source.peer != peer);
    }

    pub fn pending(&self, source: RemoteSession) -> bool {
        self.0
            .iter()
            .any(|r| r.source == source && matches!(r.outcome, Outcome::Pending))
    }

    pub fn finish(&mut self, source: RemoteSession, text: Option<&str>) -> bool {
        let Some(record) = self.0.iter_mut().find(|r| {
            r.source == source && matches!(r.outcome, Outcome::Pending | Outcome::Recording)
        }) else {
            return false;
        };
        record.outcome = match text {
            Some(text) => Outcome::Completed(Zeroizing::new(text.to_owned())),
            None => Outcome::Failed,
        };
        true
    }

    pub fn reply(&mut self, peer: DeviceId, request: &Value) -> Value {
        self.0
            .retain(|r| r.created.elapsed() < Duration::from_secs(24 * 60 * 60));
        let id = request["sessionId"].as_str().unwrap_or_default();
        let token = Uuid::try_parse(id).ok();
        let key = request["recoveryKey"]
            .as_str()
            .and_then(|s| Uuid::try_parse(s).ok());
        let record = self.0.iter().find(|r| {
            r.source.peer == peer
                && Some(r.token) == token
                && key.is_some_and(|key| bool::from(key.as_bytes().ct_eq(r.key.as_bytes())))
        });
        let result = match record.map(|r| &r.outcome) {
            Some(Outcome::Completed(text)) => json!({"kind":"completed","text":text.as_str()}),
            Some(Outcome::Failed) => json!({"kind":"failed","hasAudioRecording":false}),
            Some(Outcome::Recording | Outcome::Pending) => json!({"kind":"pending"}),
            None => json!({"kind":"unavailable"}),
        };
        json!({"type":"recovery","sessionId":id,"recovery":result})
    }
}
