//! A disconnected or wedged driver must not keep the output muted.
//! The caller signals its stream owner's stop flag when this wait fails.
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputStartError {
    Cancelled,
    Timeout,
    Disconnected,
}

impl std::fmt::Display for InputStartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Cancelled => "audio startup cancelled",
            Self::Timeout => "audio device did not respond in time",
            Self::Disconnected => "audio driver thread exited during startup",
        })
    }
}

/// Wait on a blocking worker only. Recheck cancellation even after receiving
/// readiness so that a simultaneous key release cannot publish a live stream.
pub fn wait_for_input<T>(
    ready: &Receiver<T>,
    cancelled: impl Fn() -> bool,
) -> Result<T, InputStartError> {
    wait(ready, cancelled, Duration::from_secs(4))
}

fn wait<T>(
    ready: &Receiver<T>,
    cancelled: impl Fn() -> bool,
    budget: Duration,
) -> Result<T, InputStartError> {
    let deadline = Instant::now() + budget;
    loop {
        if cancelled() {
            return Err(InputStartError::Cancelled);
        }
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .filter(|duration| !duration.is_zero())
            .ok_or(InputStartError::Timeout)?;
        match ready.recv_timeout(remaining.min(Duration::from_millis(16))) {
            Ok(_) if cancelled() => return Err(InputStartError::Cancelled),
            Ok(value) => return Ok(value),
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return Err(InputStartError::Disconnected),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, sync::mpsc};

    #[test]
    fn cancellation_racing_acknowledgement_cannot_activate_a_recording() {
        let (tx, rx) = mpsc::channel();
        tx.send(()).unwrap();
        let released = Cell::new(false);
        assert_eq!(
            wait_for_input(&rx, || released.replace(true)),
            Err(InputStartError::Cancelled)
        );
    }

    #[test]
    fn stuck_and_dead_workers_are_distinguishable_from_driver_errors() {
        let (tx, rx) = mpsc::channel();
        assert_eq!(
            wait(&rx, || false, Duration::ZERO),
            Err(InputStartError::Timeout)
        );
        tx.send(Err::<(), _>("device failure")).unwrap();
        assert_eq!(wait_for_input(&rx, || false), Ok(Err("device failure")));
        drop(tx);
        assert_eq!(
            wait_for_input(&rx, || false),
            Err(InputStartError::Disconnected)
        );
    }
}
