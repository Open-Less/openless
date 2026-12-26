use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use openless_core::{BackendError, HostAction, HostActions};

type Forward = dyn Fn(HostAction) -> Result<(), BackendError> + Send + Sync;

#[derive(Default)]
pub struct LinuxHostActions {
    presentation_disabled: bool,
    forward: Option<Arc<Forward>>,
    pending: Mutex<VecDeque<HostAction>>,
}

impl LinuxHostActions {
    pub fn direct(
        forward: impl Fn(HostAction) -> Result<(), BackendError> + Send + Sync + 'static,
    ) -> Self {
        Self {
            forward: Some(Arc::new(forward)),
            ..Self::default()
        }
    }

    pub fn headless() -> Self {
        Self {
            presentation_disabled: true,
            ..Self::default()
        }
    }

    pub fn drain(&self, mut apply: impl FnMut(HostAction)) -> usize {
        let actions = {
            let mut pending = self.pending.lock().expect("host action queue poisoned");
            pending.drain(..).collect::<Vec<_>>()
        };
        let count = actions.len();
        for action in actions {
            apply(action);
        }
        count
    }

    pub fn len(&self) -> usize {
        self.pending
            .lock()
            .expect("host action queue poisoned")
            .len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl HostActions for LinuxHostActions {
    fn request(&self, action: HostAction) -> Result<(), BackendError> {
        if let Some(forward) = &self.forward {
            return forward(action);
        }
        if self.presentation_disabled {
            return Ok(());
        }
        self.pending
            .lock()
            .expect("host action queue poisoned")
            .push_back(action);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_presentation_is_disabled_without_queueing() {
        let actions = LinuxHostActions::headless();
        for _ in 0..1000 {
            actions.request(HostAction::ShowMain).unwrap();
            actions
                .request(HostAction::Notify("private".into()))
                .unwrap();
        }
        assert!(actions.is_empty());
    }

    #[test]
    fn actions_are_drained_in_request_order() {
        let actions = LinuxHostActions::default();
        actions.request(HostAction::ShowMain).unwrap();
        actions.request(HostAction::FocusMain).unwrap();
        let mut drained = Vec::new();
        assert_eq!(actions.drain(|action| drained.push(action)), 2);
        assert_eq!(drained, vec![HostAction::ShowMain, HostAction::FocusMain]);
        assert!(actions.is_empty());
    }
}
