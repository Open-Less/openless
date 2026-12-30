//! Startup probes for Linux desktop channels that can be checked without
//! taking ownership of a user-selected input method or opening a permission
//! prompt. The hotkey manager owns its global-shortcut session, while AT-SPI
//! text access is probed independently.
//!
//! IBus registration and RemoteDesktop restoration stay user-triggered because
//! activating either can steal or compete with the currently selected input
//! method and portal session. They are reported separately in settings.

use std::time::{Duration, Instant};

/// One backend channel probe. `name` is only used for diagnostics.
pub(crate) struct Probe {
    pub name: &'static str,
    pub run: Box<dyn FnOnce() -> Result<String, String> + Send>,
}

impl Probe {
    pub fn new(
        name: &'static str,
        run: impl FnOnce() -> Result<String, String> + Send + 'static,
    ) -> Self {
        Self {
            name,
            run: Box::new(run),
        }
    }
}

#[derive(Debug)]
pub(crate) struct ProbeOutcome {
    pub name: &'static str,
    pub result: Result<String, String>,
    pub elapsed: Duration,
}

/// Run every probe on its own thread and join them all. One failing or slow
/// channel never blocks the others and never aborts the batch.
pub(crate) fn run_all(probes: Vec<Probe>) -> Vec<ProbeOutcome> {
    let handles: Vec<_> = probes
        .into_iter()
        .map(|probe| {
            let name = probe.name;
            // The clock starts inside the thread, so `elapsed` describes this
            // channel only. Measuring it after the join reported the whole
            // batch duration for whichever probe happened to finish last.
            let handle = std::thread::Builder::new()
                .name(format!("openless-probe-{name}"))
                .spawn(move || {
                    let started = Instant::now();
                    ((probe.run)(), started.elapsed())
                });
            (name, handle)
        })
        .collect();
    handles
        .into_iter()
        .map(|(name, handle)| {
            let (result, elapsed) = match handle {
                Ok(handle) => handle.join().unwrap_or_else(|_| {
                    (
                        Err("probe thread panicked before reporting a result".into()),
                        Duration::ZERO,
                    )
                }),
                Err(error) => (
                    Err(format!("probe thread could not start: {error}")),
                    Duration::ZERO,
                ),
            };
            ProbeOutcome {
                name,
                result,
                elapsed,
            }
        })
        .collect()
}

/// Log probe outcomes without ever failing startup.
pub(crate) fn report(outcomes: &[ProbeOutcome]) {
    for outcome in outcomes {
        match &outcome.result {
            Ok(message) => println!("[linux] {message}"),
            Err(error) => log::debug!(
                "[linux] startup probe '{}' unavailable after {}ms: {error}",
                outcome.name,
                outcome.elapsed.as_millis()
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    #[test]
    fn panicking_backend_does_not_abort_other_probes() {
        let outcomes = run_all(vec![
            Probe::new("panics", || panic!("backend unavailable")),
            Probe::new("ready", || Ok("connected".into())),
        ]);
        assert!(outcomes[0].result.is_err());
        assert_eq!(outcomes[1].result.as_deref(), Ok("connected"));
    }

    #[test]
    fn every_probe_runs_even_when_one_fails() {
        let calls = Arc::new(AtomicUsize::new(0));
        let probes = vec![
            {
                let calls = calls.clone();
                Probe::new("first", move || {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Ok("first".into())
                })
            },
            Probe::new("broken", || Err("no portal".into())),
            {
                let calls = calls.clone();
                Probe::new("last", move || {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Ok("last".into())
                })
            },
        ];
        let outcomes = run_all(probes);
        let names: Vec<_> = outcomes.iter().map(|outcome| outcome.name).collect();
        assert_eq!(names, ["first", "broken", "last"]);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(outcomes[1].result, Err("no portal".to_string()));
    }

    #[test]
    fn probes_run_concurrently_not_sequentially() {
        const PROBES: usize = 3;
        const DELAY_MS: u64 = 120;
        let started = Arc::new(std::sync::Mutex::new(Vec::new()));
        let probes = (0..PROBES)
            .map(|index| {
                let started = started.clone();
                Probe::new("slow", move || {
                    started.lock().unwrap().push(Instant::now());
                    std::thread::sleep(Duration::from_millis(DELAY_MS));
                    Ok(format!("{index}"))
                })
            })
            .collect();
        let outcomes = run_all(probes);
        assert_eq!(outcomes.len(), PROBES);
        assert!(outcomes.iter().all(|outcome| outcome.result.is_ok()));
        let mut start = started.lock().unwrap().clone();
        start.sort();
        let spread = start
            .last()
            .zip(start.first())
            .map(|(last, first)| last.duration_since(*first))
            .unwrap_or_default();
        assert!(
            spread < Duration::from_millis(DELAY_MS / 2),
            "probes started {spread:?} apart; they were not concurrent"
        );
    }

    #[test]
    fn each_probe_reports_only_its_own_duration() {
        // A slow probe must not be charged for, or bill, the fast one.
        let probes = vec![
            Probe::new("fast", || Ok("fast".into())),
            Probe::new("slow", || {
                std::thread::sleep(Duration::from_millis(80));
                Ok("slow".into())
            }),
        ];
        let outcomes = run_all(probes);
        assert!(
            outcomes[0].elapsed < Duration::from_millis(60),
            "{outcomes:?}"
        );
        assert!(
            outcomes[1].elapsed >= Duration::from_millis(60),
            "{outcomes:?}"
        );
    }
}
