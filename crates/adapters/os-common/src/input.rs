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
        }
    }
    /// Return true only for a recording escape pair delivered to a live listener.
    pub fn dispatch(&self, key: Key, pressed: bool) -> bool {
        let Ok(mut guard) = self.listener.lock() else {
            return false;
        };
        let Some(state) = guard.as_mut() else {
            return false;
        };
        let escape = key == Key::Escape;
        if pressed {
            if state.down.contains(&key) {
                return escape;
            }
            let registered = if escape {
                state.recording
            } else {
                state.keys.contains(&key)
            };
            if !registered {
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
        escape
    }
}
impl HotkeySource for Input {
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
        44 => Key::Named("Space".into()),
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
