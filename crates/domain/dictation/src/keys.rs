use openless_dictation_contract::*;
use openless_values::MonotonicTick;

const MAX_TAP: u64 = 350_000_000;
const GAP: u64 = 400_000_000;

#[derive(Default)]
struct Taps {
    pressed: Option<u64>,
    last: Option<u64>,
    count: u8,
}

impl Taps {
    fn release(&mut self, now: u64, required: u8) -> bool {
        if !self
            .pressed
            .take()
            .is_some_and(|start| now - start <= MAX_TAP)
        {
            self.count = 0;
            return false;
        }
        if self.last.is_none_or(|prev| now - prev > GAP) {
            self.count = 0;
        }
        self.count += 1;
        self.last = Some(now);
        if self.count == required {
            *self = Self::default();
            return true;
        }
        false
    }
}

pub(crate) enum Action {
    StartHold,
    ReleaseHold,
    Toggle(Gesture),
    Cancel,
    Translate,
}

#[derive(Default)]
pub(crate) struct Keys {
    held: Vec<Key>,
    at: Option<MonotonicTick>,
    active: bool,
    shortcut: Taps,
    shift: Taps,
}

pub(crate) fn valid(s: &Shortcut) -> bool {
    !s.chord.is_empty()
        && s.chord.iter().enumerate().all(|(i, k)| {
            !matches!(k, Key::Escape | Key::FinishRecording)
                && !matches!(k,Key::Named(s) if s.trim().is_empty())
                && !s.chord[..i].contains(k)
        })
}

impl Keys {
    pub fn reset_shift(&mut self) {
        self.shift = Taps::default();
    }
    pub fn event(
        &mut self,
        event: KeyEvent,
        shortcut: Option<&Shortcut>,
        quick: Option<(u8, Option<&Shortcut>)>,
    ) -> Option<Action> {
        let KeyEvent { key, pressed, at } = event;
        if self.at.is_some_and(|last| at < last) {
            return None;
        }
        self.at = Some(at);
        if self.held.contains(&key) == pressed {
            return None;
        }
        let now = at.0;
        if pressed {
            if key == Key::Escape {
                self.shortcut = Taps::default();
                self.reset_shift();
                self.active = false;
                return Some(Action::Cancel);
            }
            self.held.push(key.clone());
        } else {
            self.held.retain(|k| k != &key);
        }

        let bound = shortcut.is_some_and(|s| s.accepts(&key));
        if !bound
            && matches!(key, Key::Shift(_))
            && let Some((count, owner)) = quick
        {
            let alone = self.held.iter().all(|held| {
                held == &key
                    || owner.is_some_and(|s| s.accepts(held))
                    || (self.active && shortcut.is_some_and(|s| s.accepts(held)))
            });
            if alone {
                if pressed {
                    self.shift.pressed = Some(now);
                } else if self.shift.release(now, count) {
                    return Some(Action::Translate);
                }
                return None;
            }
        }
        self.reset_shift();
        let s = shortcut?;
        if !bound {
            if pressed {
                self.shortcut = Taps::default();
            }
            return None;
        }
        if pressed
            && !self.active
            && self.held.len() == s.chord.len()
            && s.chord
                .iter()
                .all(|k| self.held.iter().any(|held| k.matches_physical(held)))
        {
            self.active = true;
            return match s.gesture {
                Gesture::Hold => Some(Action::StartHold),
                Gesture::Toggle => Some(Action::Toggle(s.gesture)),
                Gesture::DoubleTap => {
                    self.shortcut.pressed = Some(now);
                    None
                }
            };
        }
        if !pressed && self.active {
            self.active = false;
            return match s.gesture {
                Gesture::Hold => Some(Action::ReleaseHold),
                Gesture::DoubleTap if self.shortcut.release(now, 2) => {
                    Some(Action::Toggle(s.gesture))
                }
                _ => None,
            };
        }
        None
    }
}

/// Recognize a non-dictation shortcut with the same timing and repeat suppression.
/// A hold emits both edges, toggles and double taps only emit activation.
pub struct GestureRecognizer {
    shortcut: Shortcut,
    keys: Keys,
}

impl GestureRecognizer {
    pub fn new(shortcut: Shortcut) -> Result<Self, crate::Error> {
        if !valid(&shortcut) {
            return Err(crate::Error::InvalidSettings);
        }
        Ok(Self {
            shortcut,
            keys: Keys::default(),
        })
    }

    pub fn held_chord(&self) -> Option<&Shortcut> {
        (self.keys.active && self.shortcut.gesture == Gesture::Hold).then_some(&self.shortcut)
    }

    pub fn key(&mut self, event: KeyEvent) -> Option<bool> {
        match self.keys.event(event, Some(&self.shortcut), None)? {
            Action::StartHold | Action::Toggle(_) => Some(true),
            Action::ReleaseHold => Some(false),
            Action::Translate | Action::Cancel => None,
        }
    }
}
