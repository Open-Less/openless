//! Capsule phase normalization, error-key resolution, and frame sequence watermark arbitration.

use serde_json::Value;
use std::collections::HashSet;

pub fn phase(data: &Value) -> &str {
    match data["state"].as_str().unwrap_or("idle") {
        "error" => "failed",
        "done" => "completed",
        state => state,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CapsuleMessage<'a> {
    Key(&'static str),
    Inserted { count: String },
    Literal(&'a str),
}

pub fn resolve_message(data: &Value) -> CapsuleMessage<'_> {
    let message = data["message"].as_str().unwrap_or_default().trim();
    match phase(data) {
        "failed" if data["selectionPolish"] != true => match message {
            "empty_transcript"
            | "emptyTranscript"
            | "未识别到语音，录音已保留，可在历史中重新转录" => {
                CapsuleMessage::Key("capsule.emptyTranscript")
            }
            "input_target_changed" => CapsuleMessage::Key("history.failedStatus.insertTargetChanged"),
            "PermissionDenied" => CapsuleMessage::Key("overview.androidMicBanner.title"),
            "Busy" => CapsuleMessage::Key("history.retranscribeErrors.Busy"),
            "Provider" | "Network" | "Timeout" => {
                CapsuleMessage::Key("history.failedStatus.transcribeFailed")
            }
            "Platform" => CapsuleMessage::Key("history.failedStatus.recordingFailed"),
            "InvalidArgument" | "InvalidState" | "Unsupported" => {
                CapsuleMessage::Key("history.retranscribeErrors.Configuration")
            }
            "Persistence" => CapsuleMessage::Key("history.retranscribeErrors.Storage"),
            "OutcomeUnknown" => CapsuleMessage::Key("history.pasteSent"),
            "Cancelled" => CapsuleMessage::Key("capsule.cancelled"),
            "Internal" | "" => CapsuleMessage::Key("capsule.error"),
            other => CapsuleMessage::Literal(other),
        },
        "completed" if data["insertStatus"].is_string() => match data["insertStatus"].as_str() {
            Some("inserted") => CapsuleMessage::Inserted {
                count: data["insertedChars"].to_string(),
            },
            Some("pasteSent") => CapsuleMessage::Key("history.pasteSent"),
            Some("copiedFallback") => CapsuleMessage::Key("common.copied"),
            _ => CapsuleMessage::Key("history.notRequested"),
        },
        _ => CapsuleMessage::Literal(message),
    }
}

#[derive(Default)]
pub struct FrameWatermark {
    pub sequence: Option<u64>,
    pub retired: HashSet<String>,
}

impl FrameWatermark {
    pub fn accept(&mut self, current_session: Option<&str>, payload: &Value) -> bool {
        let incoming_session = payload["sessionId"].as_str();
        let different = current_session != incoming_session;
        let incoming = payload["sequence"].as_u64();
        if let (Some(previous), Some(next)) = (self.sequence, incoming) {
            if next < previous || (next == previous && different) {
                return false;
            }
        }
        if different {
            if let Some(id) = incoming_session {
                if self.retired.contains(id) {
                    if payload["projected"] != true || incoming <= self.sequence {
                        return false;
                    }
                    self.retired.remove(id);
                }
            }
            if let Some(id) = current_session {
                self.retired.insert(id.to_owned());
            }
        }
        if incoming.is_some() {
            self.sequence = incoming;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn maps_errors_to_i18n_keys_and_enforces_watermark() {
        let err = json!({ "state": "error", "message": "input_target_changed" });
        assert_eq!(phase(&err), "failed");
        assert_eq!(
            resolve_message(&err),
            CapsuleMessage::Key("history.failedStatus.insertTargetChanged")
        );
        let mut wm = FrameWatermark::default();
        assert!(wm.accept(None, &json!({ "sessionId": "s1", "sequence": 5 })));
        assert!(!wm.accept(Some("s1"), &json!({ "sessionId": "s1", "sequence": 4 })));
        assert!(wm.accept(Some("s1"), &json!({ "sessionId": "s2", "sequence": 6 })));
        assert!(!wm.accept(Some("s2"), &json!({ "sessionId": "s1", "sequence": 6 })));
    }
}
