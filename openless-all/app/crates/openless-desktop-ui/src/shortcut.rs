use openless_desktop_bridge::{Message, Request};
use serde_json::json;
use std::cell::Cell;
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(crate) struct Capture {
    owner: Option<String>,
    function_key: Cell<bool>,
    recording: bool,
    pending: Option<(u64, bool, Instant)>,
    acknowledged: Option<Instant>,
    next_id: u64,
    failed: bool,
    retry_at: Option<Instant>,
    reported: bool,
}

impl Capture {
    pub(crate) fn fn_pressed(&self) -> bool {
        self.function_key.replace(false) && self.recording && self.ready()
    }

    pub(crate) fn ready(&self) -> bool {
        !self.failed
            && self
                .acknowledged
                .is_some_and(|started| started.elapsed() < Duration::from_secs(20))
    }

    pub(crate) fn failed(&self) -> bool {
        self.failed
    }

    pub(crate) fn receive(&mut self, message: &Message) -> Option<String> {
        if let Message::FnPressed { owner } = message {
            if self.recording && !self.failed && self.owner.as_ref() == Some(owner) {
                self.function_key.set(true);
            }
            return None;
        }
        let Message::Reply { id, result } = message else {
            return None;
        };
        let Some((pending_id, active, started)) = self.pending else {
            return None;
        };
        if *id != pending_id {
            return None;
        }
        self.pending = None;
        match result {
            Ok(_) if active && started.elapsed() < Duration::from_secs(10) => {
                self.acknowledged = self.recording.then_some(started);
                None
            }
            Ok(_) if !active => {
                self.function_key.set(false);
                self.owner = None;
                self.acknowledged = None;
                None
            }
            _ => {
                self.failed = true;
                self.acknowledged = None;
                self.retry_at = Some(Instant::now() + Duration::from_secs(1));
                self.report(
                    result
                        .as_ref()
                        .err()
                        .cloned()
                        .unwrap_or_else(|| "settings.permissions.hotkeyFailed".into()),
                )
            }
        }
    }

    pub(crate) fn update(&mut self, wanted: bool, sender: &SyncSender<Request>) -> Option<String> {
        if !wanted || self.failed || !self.recording {
            self.function_key.set(false);
        }
        self.recording = wanted && !self.failed && !matches!(self.pending, Some((_, false, _)));
        let mut error = None;
        if self
            .pending
            .is_some_and(|(_, _, started)| started.elapsed() >= Duration::from_secs(10))
        {
            self.pending = None;
            self.failed = true;
            self.acknowledged = None;
            error = self.report("settings.permissions.hotkeyFailed".into());
        }
        if !wanted {
            self.acknowledged = None;
        }
        if self.pending.is_some()
            || self
                .retry_at
                .is_some_and(|deadline| Instant::now() < deadline)
        {
            return error;
        }
        let active = wanted && !self.failed;
        if active && self.owner.is_none() {
            self.owner = Some(uuid::Uuid::new_v4().to_string());
        }
        let Some(owner) = self.owner.as_ref() else {
            self.failed = false;
            self.reported = false;
            return error;
        };
        if active
            && self
                .acknowledged
                .is_some_and(|started| started.elapsed() < Duration::from_secs(10))
        {
            return error;
        }
        self.next_id += 1;
        let request_id = (1_u64 << 63) | self.next_id;
        match sender.try_send(Request {
            id: request_id,
            command: "set_shortcut_recording_active".into(),
            args: json!({"active":active,"owner":owner}),
        }) {
            Ok(()) => self.pending = Some((request_id, active, Instant::now())),
            Err(_) => {
                self.failed = true;
                self.acknowledged = None;
                self.retry_at = Some(Instant::now() + Duration::from_secs(1));
                error = self.report("Desktop connection unavailable".into());
            }
        }
        error
    }

    pub(crate) fn needs_repaint(&self) -> bool {
        self.owner.is_some()
    }

    fn report(&mut self, error: String) -> Option<String> {
        self.function_key.set(false);
        if std::mem::replace(&mut self.reported, true) {
            None
        } else {
            Some(error)
        }
    }
}
