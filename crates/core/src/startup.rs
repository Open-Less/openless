//! Process startup milestones and outstanding credential reads.
use std::{sync::OnceLock, time::Instant};
static START: OnceLock<Instant> = OnceLock::new();
static TIMES: [OnceLock<u64>; 6] = [const { OnceLock::new() }; 6];
pub fn begin() {
    START.get_or_init(Instant::now);
}
#[derive(Copy, Clone, Debug)]
pub enum Step {
    Host,
    Platform,
    Window,
    Frame,
    Core,
    Data,
}
pub fn mark(step: Step) {
    TIMES[step as usize].get_or_init(|| {
        let us = START.get_or_init(Instant::now).elapsed().as_micros() as u64;
        log::debug!("Startup {step:?} {:.2} ms", us as f64 / 1000.);
        us
    });
}
pub fn times() -> [Option<u64>; 6] {
    std::array::from_fn(|i| TIMES[i].get().copied())
}

static KEYCHAIN_READS: std::sync::LazyLock<tokio::sync::watch::Sender<usize>> =
    std::sync::LazyLock::new(|| tokio::sync::watch::channel(0).0);

pub fn reading_keychain() -> Option<impl Drop> {
    struct Read;
    impl Drop for Read {
        fn drop(&mut self) {
            KEYCHAIN_READS.send_modify(|count| *count -= 1);
        }
    }
    TIMES[Step::Host as usize].get().is_none().then(|| {
        KEYCHAIN_READS.send_modify(|count| *count += 1);
        Read
    })
}

/// Always send the initial state, including when a read began before the loading window opened.
pub struct CredentialActivity(tokio::sync::watch::Receiver<usize>);

impl CredentialActivity {
    pub fn subscribe() -> Self {
        let mut state = KEYCHAIN_READS.subscribe();
        state.mark_changed();
        Self(state)
    }

    pub async fn next_busy(&mut self) -> Option<bool> {
        self.0.changed().await.ok()?;
        Some(*self.0.borrow_and_update() > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn loading_state_survives_overlapping_credential_reads() {
        let a = reading_keychain().unwrap();
        let mut activity = CredentialActivity::subscribe();
        assert_eq!(activity.next_busy().await, Some(true));
        let b = reading_keychain().unwrap();
        drop(a);
        assert_eq!(activity.next_busy().await, Some(true));
        drop(b);
        assert_eq!(activity.next_busy().await, Some(false));
    }
}
