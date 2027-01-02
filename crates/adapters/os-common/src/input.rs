use super::now;
use futures::channel::mpsc;
use openless_dictation_contract::*;
use openless_values::{BoxStream, Stream};
use std::{
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};

type Transition = Result<KeyEvent, HostError>;
struct Listener {
    keys: Vec<Key>,
    down: Vec<Key>,
    tx: mpsc::Sender<Transition>,
    recording: bool,
    modifiers: Vec<Key>,
    finish_enabled: bool,
    enter_down: Option<bool>,
}
struct Feed {
    rx: mpsc::Receiver<Transition>,
    owner: Option<Input>,
}
impl Stream for Feed {
    type Item = Transition;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        futures::Stream::poll_next(Pin::new(&mut self.rx), cx)
    }
}
impl Drop for Feed {
    fn drop(&mut self) {
        if let Some(owner) = self.owner.take() {
            // Keep the subscription slot reserved while the OS hook is removed.
            if let Some(listener) = owner.listener.lock().unwrap().as_mut() {
                listener.recording = false;
                listener.down.clear();
                listener.tx.close_channel();
            }
            (owner.stop)();
            *owner.listener.lock().unwrap() = None;
        }
    }
}

#[derive(Clone)]
pub struct Input {
    listener: Arc<Mutex<Option<Listener>>>,
    start: fn() -> Result<(), HostError>,
    stop: fn(),
}
impl Input {
    pub fn new(start: fn() -> Result<(), HostError>, stop: fn()) -> Self {
        Self {
            listener: Default::default(),
            start,
            stop,
        }
    }
    pub fn recording(&self, active: bool) {
        if let Some(listener) = self.listener.lock().unwrap().as_mut() {
            listener.recording = active;
            if !active {
                listener.finish_enabled = false;
            }
        }
    }
    pub fn consumes_enter(&self) -> bool {
        self.listener
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|s| s.recording && s.finish_enabled)
    }
    pub fn dispatch(&self, key: Key, pressed: bool) -> bool {
        self.dispatch_with_modifiers(key, pressed, false)
    }
    /// Native flags also cover a modifier already held when the hook was installed.
    pub fn dispatch_with_modifiers(&self, key: Key, pressed: bool, modified: bool) -> bool {
        self.deliver(key, pressed, modified, false)
    }
    /// Reserve a system action only if an explicit binding receives its key.
    pub fn intercept_registered(&self, key: Key, pressed: bool) -> bool {
        self.deliver(key, pressed, false, true)
    }
    fn deliver(&self, key: Key, pressed: bool, modified: bool, exclusive: bool) -> bool {
        let Ok(mut guard) = self.listener.lock() else {
            return false;
        };
        let Some(state) = guard.as_mut() else {
            return false;
        };
        if matches!(
            key,
            Key::Control(_) | Key::Alt(_) | Key::Meta(_) | Key::Shift(_)
        ) || matches!(&key,Key::Named(name) if name=="Fn")
        {
            state.modifiers.retain(|held| held != &key);
            if pressed {
                state.modifiers.push(key.clone());
            }
        }
        if matches!(&key,Key::Named(name) if name.eq_ignore_ascii_case("enter")) {
            // Decide once on the physical down edge. A repeated key cannot
            // change ownership halfway through a pair when recording ends.
            let intercepted = if pressed {
                if let Some(previous) = state.enter_down {
                    return previous;
                }
                let eligible = state.recording
                    && state.finish_enabled
                    && !modified
                    && state.modifiers.is_empty();
                state.enter_down = Some(eligible);
                eligible
            } else {
                state.enter_down.take() == Some(true)
            };
            if intercepted {
                if state
                    .tx
                    .try_send(Ok(KeyEvent {
                        key: Key::FinishRecording,
                        pressed,
                        at: now(),
                    }))
                    .is_err()
                {
                    state.tx.close_channel();
                    state.enter_down = Some(false);
                    return !pressed;
                }
                return true;
            }
        }
        let escape = key == Key::Escape;
        let registered = if escape {
            state.recording
        } else {
            state
                .keys
                .iter()
                .any(|binding| binding.matches_physical(&key))
        };
        let consume = escape || (exclusive && registered);
        if pressed {
            if state.down.contains(&key) {
                return consume;
            }
            // A second key must invalidate an in-flight standalone modifier
            // gesture. No unrelated key is forwarded outside an active chord.
            let chord_held = state.down.iter().any(|held| {
                state
                    .keys
                    .iter()
                    .any(|binding| binding.matches_physical(held))
            });
            if !registered && (escape || !chord_held) {
                return false;
            }
            state.down.push(key.clone());
        } else if let Some(index) = state.down.iter().position(|k| k == &key) {
            state.down.swap_remove(index);
        } else {
            return false;
        }
        if state
            .tx
            .try_send(Ok(KeyEvent {
                key,
                pressed,
                at: now(),
            }))
            .is_err()
        {
            state.tx.close_channel();
            state.down.clear();
            return false;
        }
        consume
    }
}
impl HotkeySource for Input {
    fn consume_enter(&self, enabled: bool) {
        if let Some(s) = self.listener.lock().unwrap().as_mut() {
            s.finish_enabled = enabled;
        }
    }
    fn recording(&self, active: bool) {
        Input::recording(self, active);
    }
    fn listen(&self, shortcuts: Vec<Shortcut>) -> BoxStream<'static, Transition> {
        let (mut tx, rx) = mpsc::channel(128);
        let mut feed = Feed { rx, owner: None };
        {
            let mut state = self.listener.lock().unwrap();
            if state.is_some()
                || shortcuts.iter().enumerate().any(|(i, s)| {
                    s.chord.is_empty() || shortcuts[..i].iter().any(|other| s.chord == other.chord)
                })
            {
                let _ = tx.try_send(Err(HostError::ShortcutConflict));
                return Box::pin(feed);
            }
            let keys = shortcuts.into_iter().flat_map(|s| s.chord).collect();
            *state = Some(Listener {
                keys,
                tx,
                down: vec![],
                recording: false,
                finish_enabled: false,
                modifiers: vec![],
                enter_down: None,
            });
        }
        if let Err(error) = (self.start)() {
            if let Some(mut state) = self.listener.lock().unwrap().take() {
                let _ = state.tx.try_send(Err(error));
            }
        } else {
            feed.owner = Some(self.clone());
        }
        Box::pin(feed)
    }
}

/// HID keyboard page usages are independent of locale and keyboard layout.
pub fn physical_key(usage: u16) -> Option<Key> {
    Some(match usage {
        224 => Key::Control(Side::Left),
        225 => Key::Shift(Side::Left),
        226 => Key::Alt(Side::Left),
        227 => Key::Meta(Side::Left),
        228 => Key::Control(Side::Right),
        229 => Key::Shift(Side::Right),
        230 => Key::Alt(Side::Right),
        231 => Key::Meta(Side::Right),
        41 => Key::Escape,
        42 => Key::Named("Backspace".into()),
        44 => Key::Named("Space".into()),
        45..=49 => Key::Named(["-", "=", "[", "]", "\\"][usize::from(usage - 45)].into()),
        51..=56 => Key::Named([";", "'", "`", ",", ".", "/"][usize::from(usage - 51)].into()),
        57 => Key::Named("CapsLock".into()),
        76 => Key::Named("Delete".into()),
        79..=82 => Key::Named(
            ["ArrowRight", "ArrowLeft", "ArrowDown", "ArrowUp"][usize::from(usage - 79)].into(),
        ),
        104..=111 => Key::Named(format!("F{}", usage - 91)),
        40 => Key::Named("Enter".into()),
        43 => Key::Named("Tab".into()),
        4..=29 => Key::Named(((usage as u8 - 4 + b'A') as char).to_string()),
        30..=39 => Key::Named(((usage - 29) % 10).to_string()),
        58..=69 => Key::Named(format!("F{}", usage - 57)),
        0xff => Key::Named("Fn".into()),
        _ => return None,
    })
}
impl Input {
    pub fn is_recording(&self) -> bool {
        self.listener
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|listener| listener.recording)
    }
    pub fn disconnected(&self, error: HostError) {
        if let Some(listener) = self.listener.lock().unwrap().as_mut() {
            let _ = listener.tx.try_send(Err(error));
            listener.tx.close_channel();
        }
    }
}
