//! Local, opt-in diagnostics. Only run-local recording numbers leave this module.

use crate::{BackendEvent, BackendEventKind, SessionId};
use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const RECENT_RECORDINGS: usize = 4;
const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(crate) struct MainDictationTrace(OnceLock<Mutex<Run>>);

struct Run {
    token: u64,
    started: Instant,
    recordings: VecDeque<Recording>,
}

struct Recording {
    id: SessionId,
    number: u64,
    samples: [Option<Instant>; 2],
    started: Instant,
    first: [bool; 2],
}

impl MainDictationTrace {
    pub(crate) fn enable(&self) {
        self.0.get_or_init(|| {
            Mutex::new(Run {
                token: uuid::Uuid::new_v4().as_u128() as u64,
                started: Instant::now(),
                recordings: VecDeque::with_capacity(RECENT_RECORDINGS),
            })
        });
    }

    pub(crate) fn enabled(&self) -> bool {
        self.0.get().is_some()
    }

    pub(crate) fn begin(&self, id: SessionId) {
        let Some(mut run) = self.0.get().and_then(|run| run.lock().ok()) else {
            return;
        };
        let previous = run
            .recordings
            .back()
            .map_or(0, |recording| recording.number);
        let number = previous + 1;
        if run.recordings.len() == RECENT_RECORDINGS {
            run.recordings.pop_front();
        }
        run.recordings.push_back(Recording {
            id,
            number,
            samples: [None; 2],
            started: Instant::now(),
            first: [false; 2],
        });
        run.log(number, format_args!("stage=begin previous={previous}"));
    }

    /// First visible payload (not an empty SSE event, reasoning or a
    /// final marker). Different recordings may be in flight concurrently.
    pub(crate) fn first_content(&self, id: SessionId, polish: bool) {
        let Some(mut run) = self.0.get().and_then(|run| run.lock().ok()) else {
            return;
        };
        let Some(recording) = run.recordings.iter_mut().find(|r| r.id == id) else {
            return;
        };
        if std::mem::replace(&mut recording.first[usize::from(polish)], true) {
            return;
        }
        let number = recording.number;
        let stage = if polish {
            "first_polish_text"
        } else {
            "first_asr_text"
        };
        run.log(number, format_args!("stage={stage}"));
    }

    pub(crate) fn app_route(&self, event: &BackendEvent, emitted: bool) {
        let Some(id) = event.session_id else { return };
        if let BackendEventKind::TranscriptDelta(delta) = &event.kind {
            self.sample(
                id,
                usize::from(delta.is_final),
                format_args!(
                    "stage=app_route sequence={} final={} emitted={emitted}",
                    event.sequence, delta.is_final
                ),
            );
        }
    }

    pub(crate) fn previous(&self, id: SessionId) -> Option<Option<SessionId>> {
        let run = self.0.get()?.lock().ok()?;
        let index = run
            .recordings
            .iter()
            .position(|recording| recording.id == id)?;
        Some(
            index
                .checked_sub(1)
                .map(|previous| run.recordings[previous].id),
        )
    }

    pub(crate) fn record(&self, id: SessionId, message: std::fmt::Arguments<'_>) {
        let Some(run) = self.0.get().and_then(|run| run.lock().ok()) else {
            return;
        };
        if let Some(recording) = run.recordings.iter().find(|recording| recording.id == id) {
            run.log(recording.number, message);
        }
    }

    fn sample(&self, id: SessionId, slot: usize, message: std::fmt::Arguments<'_>) {
        let Some(mut run) = self.0.get().and_then(|run| run.lock().ok()) else {
            return;
        };
        let Some(recording) = run
            .recordings
            .iter_mut()
            .find(|recording| recording.id == id)
        else {
            return;
        };
        let last = &mut recording.samples[slot];
        let now = Instant::now();
        if last.is_some_and(|last| now.duration_since(last) < SAMPLE_INTERVAL) {
            return;
        }
        *last = Some(now);
        let number = recording.number;
        run.log(number, message);
    }
}

impl Run {
    fn log(&self, number: u64, message: std::fmt::Arguments<'_>) {
        let Some(recording) = self.recordings.iter().find(|r| r.number == number) else {
            return;
        };
        let recording_us = recording.started.elapsed().as_micros();
        log::info!(
            "[main-dictation-trace] run={:016x} recording={number} elapsed_ms={} {message} recording_us={recording_us}",
            self.token,
            self.started.elapsed().as_millis()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timing_is_opt_in_and_first_content_is_scoped_to_one_recording() {
        crate::testing::logging::start();
        let trace = MainDictationTrace::default();
        let id = SessionId::new();
        trace.begin(id);
        trace.first_content(id, true);
        assert!(!trace.enabled());
        trace.enable();
        let prefix = format!(
            "[main-dictation-trace] run={:016x}",
            trace.0.get().unwrap().lock().unwrap().token
        );
        for session in [id, SessionId::new()] {
            trace.begin(session);
            for _ in 0..3 {
                trace.first_content(session, false);
                trace.first_content(session, true);
            }
        }
        let lines = crate::testing::logging::matching(&prefix);
        for stage in ["stage=first_asr_text", "stage=first_polish_text"] {
            assert_eq!(lines.iter().filter(|line| line.contains(stage)).count(), 2);
        }
        // The external Linux desktop harness parses this exact prefix.
        for line in &lines {
            let fields = line.split_once(" elapsed_ms=").unwrap().1;
            let (elapsed, event) = fields.split_once(' ').unwrap();
            assert!(elapsed.parse::<u128>().is_ok());
            assert!(event.starts_with("stage="));
        }
        assert!(lines
            .iter()
            .all(|line| line.contains("recording_us=") && !line.contains(&id.to_string())));
    }
}
