//! A per-profile opt-in ring. Keep provider terms only, with no access to
//! request bodies, audio, authentication or URLs. Late sends cannot enter a new run.
use super::*;
use openless_values::Generation;
use std::sync::Mutex;
use tokio::time::Instant;

#[derive(Default, Clone)]
pub(super) struct Capture(Arc<Mutex<Option<Window>>>);
struct Window {
    until: Instant,
    data: HotwordTrace,
}
impl Capture {
    pub(super) fn control(
        &self,
        action: TraceControl,
    ) -> Result<Option<HotwordTrace>, ProviderError> {
        let mut state = self.0.lock().map_err(|_| ServiceUnavailable)?;
        state.take_if(|w| w.until <= Instant::now());
        match action {
            TraceControl::Start => {
                let generation = Generation(getrandom::u64().map_err(|_| ServiceUnavailable)?);
                let handle =
                    tokio::runtime::Handle::try_current().map_err(|_| ServiceUnavailable)?;
                let until = Instant::now() + Duration::from_secs(300);
                let weak = Arc::downgrade(&self.0);
                *state = Some(Window {
                    until,
                    data: HotwordTrace {
                        generation,
                        requests: Vec::new(),
                    },
                });
                handle.spawn(async move {
                    tokio::time::sleep_until(until).await;
                    if let Some(state) = weak.upgrade()
                        && let Ok(mut window) = state.lock()
                    {
                        window.take_if(|w| w.data.generation == generation);
                    }
                });
            }
            TraceControl::Read(id) if state.as_ref().is_none_or(|w| w.data.generation != id) => {
                return Ok(None);
            }
            TraceControl::Read(_) => (),
            TraceControl::Stop(id) => {
                state.take_if(|w| w.data.generation == id);
                return Ok(None);
            }
        }
        Ok(state.as_ref().map(|w| w.data.clone()))
    }
    pub(super) fn current(&self) -> Option<Generation> {
        self.0
            .lock()
            .ok()?
            .as_ref()
            .filter(|w| w.until > Instant::now())
            .map(|w| w.data.generation)
    }
    pub(super) fn record(
        &self,
        id: Option<Generation>,
        service: &str,
        candidate_count: usize,
        terms: &[String],
    ) {
        if let Some(id) = id
            && let Ok(mut guard) = self.0.lock()
            && let Some(w) = guard.as_mut()
            && w.data.generation == id
            && w.until > Instant::now()
        {
            let requests = &mut w.data.requests;
            if requests.len() == 20 {
                requests.remove(0);
            }
            requests.push(HotwordRequest {
                service: ServiceId(service.into()),
                candidate_count,
                sent: terms
                    .iter()
                    .take(80)
                    .map(|term| term.chars().take(256).collect())
                    .collect(),
            });
        }
    }
}
