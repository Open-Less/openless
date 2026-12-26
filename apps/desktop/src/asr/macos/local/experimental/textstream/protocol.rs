use openless_core::{BackendError, BackendErrorCode};
use serde::Deserialize;

pub const MAX_EVENT_BYTES: usize = 1_000_000;
/// Fixed loopback SSE subscriber contract advertised in `experimentalAsr.streamHint`.
pub const DEFAULT_SSE_PORT: u16 = 7890;

fn error(message: impl std::fmt::Display) -> BackendError {
    BackendError::new(BackendErrorCode::Provider, message.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SseStatus {
    Listening,
    Disabled,
    Unavailable,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SseReason {
    PortInUse,
    PermissionDenied,
    InvalidPort,
    BindFailed,
    InitFailed,
    PublishFailed,
    #[serde(other)]
    Unknown,
}

impl SseReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PortInUse => "port_in_use",
            Self::PermissionDenied => "permission_denied",
            Self::InvalidPort => "invalid_port",
            Self::BindFailed => "bind_failed",
            Self::InitFailed => "init_failed",
            Self::PublishFailed => "publish_failed",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SseInfo {
    pub status: SseStatus,
    #[serde(default)]
    pub reason: Option<SseReason>,
}

impl SseInfo {
    pub fn reason_label(&self) -> &'static str {
        self.reason.map_or("unknown", SseReason::as_str)
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Device {
    Gpu,
    Cpu,
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Event {
    Ready {
        protocol: u32,
        #[serde(default)]
        device: Device,
        #[serde(default)]
        sse: Option<SseInfo>,
    },
    Stream {
        finalized: String,
        draft: String,
        sequence: u64,
        #[serde(default)]
        sse: Option<SseInfo>,
    },
    Final {
        finalized: String,
        draft: String,
        sequence: u64,
        #[serde(default)]
        sse: Option<SseInfo>,
    },
    Error {
        message: String,
        #[serde(default)]
        retry_cpu: bool,
    },
}
pub enum Update {
    Ready {
        device: Device,
        sse: Option<SseInfo>,
    },
    Preview {
        finalized: String,
        draft: String,
        sse: Option<SseInfo>,
    },
    Finalized {
        sse: Option<SseInfo>,
    },
}
#[derive(Default)]
pub struct Decoder {
    ready: bool,
    sequence: u64,
    terminal: Option<String>,
}
impl Decoder {
    pub fn push(&mut self, line: &str) -> Result<Update, BackendError> {
        if line.len() > MAX_EVENT_BYTES {
            return Err(error("Oversized TextStream response"));
        }
        match serde_json::from_str::<Event>(line).map_err(error)? {
            Event::Ready {
                protocol: 1,
                device,
                sse,
            } if !self.ready => {
                self.ready = true;
                Ok(Update::Ready { device, sse })
            }
            Event::Stream {
                finalized,
                draft,
                sequence,
                sse,
            } if self.ready && self.terminal.is_none() => {
                if sequence <= self.sequence {
                    return Err(error("Out-of-order TextStream snapshot"));
                }
                self.sequence = sequence;
                Ok(Update::Preview {
                    finalized,
                    draft,
                    sse,
                })
            }
            Event::Final {
                finalized,
                draft,
                sequence,
                sse,
            } if self.ready && self.terminal.is_none() => {
                if !draft.is_empty() || sequence <= self.sequence {
                    return Err(error("Invalid TextStream final snapshot"));
                }
                self.terminal = Some(finalized);
                Ok(Update::Finalized { sse })
            }
            Event::Error { message, retry_cpu } => {
                Err(error(message).retryable(!self.ready && retry_cpu))
            }
            _ => Err(error("Unexpected TextStream protocol event")),
        }
    }
    pub fn finish(self) -> Result<String, BackendError> {
        self.terminal
            .ok_or_else(|| error("TextStream ended without a finalized transcript"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ready() -> Decoder {
        let mut decoder = Decoder::default();
        decoder.push(r#"{"type":"ready","protocol":1}"#).unwrap();
        decoder
    }
    #[test]
    fn revisions_replace_unicode_previews_and_only_final_output_is_committed() {
        let mut decoder = ready();
        let mut text = openless_core::TranscriptAccumulator::default();
        for event in [
            r#"{"type":"stream","sequence":1,"finalized":"你好","draft":"啊，今天"}"#,
            r#"{"type":"stream","sequence":2,"finalized":"你好","draft":"！"}"#,
        ] {
            let Update::Preview {
                finalized, draft, ..
            } = decoder.push(event).unwrap()
            else {
                panic!()
            };
            text.apply(&openless_core::TranscriptDelta {
                text: finalized + draft.as_str(),
                offset: 0,
                is_final: false,
            })
            .unwrap();
        }
        assert_eq!(text.text(), "你好！");
        decoder
            .push(r#"{"type":"final","sequence":3,"finalized":"你好，世界。","draft":""}"#)
            .unwrap();
        assert_eq!(decoder.finish().unwrap(), "你好，世界。");
    }
    #[test]
    fn eof_or_cancel_never_promotes_an_unconfirmed_draft() {
        let mut decoder = ready();
        decoder
            .push(r#"{"type":"stream","sequence":1,"finalized":"a","draft":"guess"}"#)
            .unwrap();
        assert!(decoder.finish().is_err());
    }
    #[test]
    fn rejects_invalid_handshake_order_and_terminal_drafts() {
        let fault = r#"{"type":"error","message":"device unavailable","retry_cpu":true}"#;
        assert!(Decoder::default()
            .push(fault)
            .is_err_and(|error| error.retryable));
        assert!(ready().push(fault).is_err_and(|error| !error.retryable));
        assert!(Decoder::default()
            .push(r#"{"type":"ready","protocol":2}"#)
            .is_err());
        let mut decoder = ready();
        let event = r#"{"type":"stream","sequence":1,"finalized":"a","draft":"b"}"#;
        decoder.push(event).unwrap();
        assert!(decoder.push(event).is_err());
        assert!(decoder
            .push(r#"{"type":"final","sequence":2,"finalized":"a","draft":"b"}"#)
            .is_err());
        assert!(decoder.push("not json").is_err());
    }

    #[test]
    fn non_fatal_sse_metadata_is_optional_and_tolerates_unknown_variants() {
        assert_eq!(DEFAULT_SSE_PORT, 7890);
        let mut legacy = Decoder::default();
        assert!(matches!(
            legacy.push(r#"{"type":"ready","protocol":1}"#).unwrap(),
            Update::Ready {
                device: Device::Unknown,
                sse: None
            }
        ));

        let mut conflict = Decoder::default();
        let Update::Ready { sse: Some(info), .. } = conflict
            .push(r#"{"type":"ready","protocol":1,"sse":{"status":"unavailable","reason":"port_in_use"}}"#)
            .unwrap()
        else {
            panic!("expected ready with sse metadata");
        };
        assert_eq!(info.status, SseStatus::Unavailable);
        assert_eq!(info.reason, Some(SseReason::PortInUse));
        assert_eq!(info.reason_label(), "port_in_use");

        let Update::Preview {
            finalized,
            draft,
            sse: Some(publish_issue),
        } = conflict
            .push(r#"{"type":"stream","sequence":1,"finalized":"你","draft":"好","sse":{"status":"unavailable","reason":"publish_failed"}}"#)
            .unwrap()
        else {
            panic!("expected preview with sse metadata");
        };
        assert_eq!(finalized + draft.as_str(), "你好");
        assert_eq!(publish_issue.reason, Some(SseReason::PublishFailed));

        let Update::Finalized { sse: Some(future) } = conflict
            .push(r#"{"type":"final","sequence":2,"finalized":"你好。","draft":"","sse":{"status":"future_state","reason":"future_reason"}}"#)
            .unwrap()
        else {
            panic!("expected final with unknown future sse metadata");
        };
        assert_eq!(future.status, SseStatus::Unknown);
        assert_eq!(future.reason, Some(SseReason::Unknown));
        assert_eq!(conflict.finish().unwrap(), "你好。");

        let mut disabled = Decoder::default();
        let Update::Ready {
            sse: Some(info), ..
        } = disabled
            .push(r#"{"type":"ready","protocol":1,"sse":{"status":"disabled"}}"#)
            .unwrap()
        else {
            panic!("expected ready with disabled sse metadata");
        };
        assert_eq!(info.status, SseStatus::Disabled);
        assert_eq!(info.reason, None);
    }
}
