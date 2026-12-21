use crate::{
    combo_hotkey::{ComboHotkeyError as Error, ComboHotkeyEvent as Edge},
    types::ShortcutBinding,
};
use parking_lot::Mutex;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
        Arc,
    },
    time::Instant,
};

#[cfg(windows)]
#[path = "../../../platforms/windows/host/src/mouse_hook.rs"]
mod platform;

struct Binding {
    button: u8,
    modifiers: [bool; 4],
    held: bool,
    muted: Arc<AtomicBool>,
    send: Sender<Edge>,
}

static ACTIVE: Mutex<Option<Binding>> = Mutex::new(None);

pub struct MouseDictationMonitor {
    #[cfg(windows)]
    _hook: platform::HookThread,
}

impl MouseDictationMonitor {
    pub fn start(
        binding: ShortcutBinding,
        send: Sender<Edge>,
        muted: Arc<AtomicBool>,
    ) -> Result<Self, Error> {
        let button = match binding.primary.trim().to_ascii_uppercase().as_str() {
            "MOUSE4" => 4,
            "MOUSE5" => 5,
            _ => return Err(Error::UnsupportedKey(binding.primary)),
        };
        let mut modifiers = [false; 4];
        for modifier in binding.modifiers {
            let slot = match modifier.trim().to_ascii_lowercase().as_str() {
                "ctrl" | "control" => 0,
                "alt" | "option" | "opt" => 1,
                "shift" => 2,
                "cmd" | "command" if cfg!(windows) => 0,
                "cmd" | "command" | "super" | "meta" | "win" => 3,
                _ => return Err(Error::UnsupportedModifier(modifier)),
            };
            modifiers[slot] = true;
        }
        let mut active = ACTIVE.lock();
        if active.is_some() {
            return Err(Error::RegisterFailed(
                "Mouse shortcut already active".into(),
            ));
        }
        #[cfg(windows)]
        let hook = platform::HookThread::start().map_err(Error::RegisterFailed)?;
        *active = Some(Binding {
            button,
            modifiers,
            held: false,
            muted,
            send,
        });
        Ok(Self {
            #[cfg(windows)]
            _hook: hook,
        })
    }
}

pub(crate) fn handle_button(button: u8, down: bool, modifiers: [bool; 4]) -> bool {
    let mut state = ACTIVE.lock();
    let Some(binding) = state.as_mut().filter(|b| b.button == button) else {
        return false;
    };
    if binding.held == down {
        return binding.held;
    }
    if down && (binding.muted.load(Ordering::Acquire) || binding.modifiers != modifiers) {
        return false;
    }
    let at = Instant::now();
    let edge = if down {
        Edge::Pressed { at }
    } else {
        Edge::Released { at }
    };
    let sent = binding.send.send(edge).is_ok();
    binding.held = down && sent;
    sent || !down
}

fn release_held(binding: &mut Binding) {
    if std::mem::take(&mut binding.held) {
        let _ = binding.send.send(Edge::Released { at: Instant::now() });
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn release() {
    if let Some(binding) = ACTIVE.lock().as_mut() {
        release_held(binding);
    }
}

impl Drop for MouseDictationMonitor {
    fn drop(&mut self) {
        if let Some(mut binding) = ACTIVE.lock().take() {
            release_held(&mut binding);
        }
    }
}
