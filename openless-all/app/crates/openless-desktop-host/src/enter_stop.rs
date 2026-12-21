use std::sync::Arc;

use openless_core::SessionId;

pub type EnterStopProvider = Arc<dyn Fn() -> Option<SessionId> + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnterKey {
    Main,
    Keypad,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct EnterGesture {
    held: bool,
    consumed: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EnterStopDecision {
    pub stop: Option<SessionId>,
    pub consume: bool,
}

/// Per-key physical Enter gesture state shared by native desktop keyboard hooks.
///
/// Tracks main Return and keypad Enter independently so:
/// - Key repeats while held never re-query the session provider or stop a later session.
/// - An accepted press consumes its matching repeats and key-up even if dictation phase
///   or shortcut-recording state changes before release.
/// - Synthetic/injected events bypass the state machine completely.
#[derive(Debug, Default)]
pub struct EnterStopState {
    main: EnterGesture,
    keypad: EnterGesture,
}

impl EnterStopState {
    fn gesture_mut(&mut self, key: EnterKey) -> &mut EnterGesture {
        match key {
            EnterKey::Main => &mut self.main,
            EnterKey::Keypad => &mut self.keypad,
        }
    }

    pub fn key_down(
        &mut self,
        key: EnterKey,
        eligible: bool,
        provider: impl FnOnce() -> Option<SessionId>,
    ) -> EnterStopDecision {
        let gesture = self.gesture_mut(key);
        if gesture.held {
            return EnterStopDecision {
                stop: None,
                consume: gesture.consumed,
            };
        }
        gesture.held = true;
        gesture.consumed = false;
        if eligible {
            if let Some(session_id) = provider() {
                gesture.consumed = true;
                return EnterStopDecision {
                    stop: Some(session_id),
                    consume: true,
                };
            }
        }
        EnterStopDecision::default()
    }

    pub fn key_up(&mut self, key: EnterKey) -> EnterStopDecision {
        let gesture = self.gesture_mut(key);
        let consume = gesture.held && gesture.consumed;
        gesture.held = false;
        gesture.consumed = false;
        EnterStopDecision {
            stop: None,
            consume,
        }
    }

    pub fn reset(&mut self) {
        self.main = EnterGesture::default();
        self.keypad = EnterGesture::default();
    }
}

pub fn enter_stop_event(
    state: &mut EnterStopState,
    key: EnterKey,
    down: bool,
    synthetic: bool,
    eligible: bool,
    provider: impl FnOnce() -> Option<SessionId>,
) -> EnterStopDecision {
    if synthetic {
        return EnterStopDecision::default();
    }
    if down {
        state.key_down(key, eligible, provider)
    } else {
        state.key_up(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unconsumed_hold_never_stops_on_repeat_until_release() {
        let mut state = EnterStopState::default();
        assert_eq!(
            state.key_down(EnterKey::Main, false, || Some(SessionId::new())),
            EnterStopDecision::default()
        );
        assert_eq!(
            state.key_down(EnterKey::Main, true, || panic!("repeat must not query provider")),
            EnterStopDecision::default()
        );
        assert_eq!(state.key_up(EnterKey::Main), EnterStopDecision::default());
    }

    #[test]
    fn consumes_one_eligible_gesture_plus_repeat_and_release() {
        let mut state = EnterStopState::default();
        let session_id = SessionId::new();
        assert_eq!(
            state.key_down(EnterKey::Main, true, || Some(session_id)),
            EnterStopDecision {
                stop: Some(session_id),
                consume: true,
            }
        );
        assert_eq!(
            state.key_down(EnterKey::Main, true, || panic!("repeat must not query provider")),
            EnterStopDecision {
                stop: None,
                consume: true,
            }
        );
        assert_eq!(
            state.key_up(EnterKey::Main),
            EnterStopDecision {
                stop: None,
                consume: true,
            }
        );
        assert_eq!(
            state.key_down(EnterKey::Main, true, || None),
            EnterStopDecision::default()
        );
    }

    #[test]
    fn keeps_main_and_keypad_gestures_independent() {
        let mut state = EnterStopState::default();
        let main_id = SessionId::new();
        let keypad_id = SessionId::new();
        assert_eq!(
            state.key_down(EnterKey::Main, true, || Some(main_id)).stop,
            Some(main_id)
        );
        assert_eq!(
            state.key_down(EnterKey::Keypad, true, || Some(keypad_id)).stop,
            Some(keypad_id)
        );
        assert!(state.key_up(EnterKey::Main).consume);
        assert!(state.key_up(EnterKey::Keypad).consume);
    }

    #[test]
    fn synthetic_interleaving_preserves_physical_gesture() {
        let mut state = EnterStopState::default();
        let session_id = SessionId::new();
        assert_eq!(
            enter_stop_event(&mut state, EnterKey::Main, true, false, true, || Some(session_id)),
            EnterStopDecision {
                stop: Some(session_id),
                consume: true,
            }
        );
        assert_eq!(
            enter_stop_event(&mut state, EnterKey::Main, true, true, true, || {
                panic!("synthetic down must not query provider")
            }),
            EnterStopDecision::default()
        );
        assert_eq!(
            enter_stop_event(&mut state, EnterKey::Main, false, true, true, || {
                panic!("synthetic up must not query provider")
            }),
            EnterStopDecision::default()
        );
        assert_eq!(
            state.key_down(EnterKey::Main, true, || panic!("physical repeat must not re-query")),
            EnterStopDecision {
                stop: None,
                consume: true,
            }
        );
        assert!(state.key_up(EnterKey::Main).consume);
    }

    #[test]
    fn reset_clears_held_gestures() {
        let mut state = EnterStopState::default();
        let session_id = SessionId::new();
        assert!(state.key_down(EnterKey::Main, true, || Some(session_id)).consume);
        state.reset();
        assert!(!state.key_up(EnterKey::Main).consume);
    }
}
