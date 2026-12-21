use crate::{
    global_hotkey_runtime::RegisteredHotkey,
    shortcut_binding::{parse_global_hotkey, ShortcutBindingError},
    types::ShortcutBinding,
};
use global_hotkey::HotKeyState;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComboHotkeyEvent {
    Pressed { at: Instant },
    Released { at: Instant },
}

#[derive(Debug, thiserror::Error)]
pub enum ComboHotkeyError {
    #[error("Unsupported modifier: {0}")]
    UnsupportedModifier(String),
    #[error("Unsupported key: {0}")]
    UnsupportedKey(String),
    #[error("Could not register shortcut: {0}")]
    RegisterFailed(String),
}

pub struct ComboHotkeyMonitor {
    _registration: RegisteredHotkey,
}

impl ComboHotkeyMonitor {
    pub fn start(
        binding: &ShortcutBinding,
        mut route: impl FnMut(ComboHotkeyEvent) + Send + 'static,
    ) -> Result<Self, ComboHotkeyError> {
        let key = parse_global_hotkey(binding).map_err(|error| match error {
            ShortcutBindingError::UnsupportedModifier(m) => {
                ComboHotkeyError::UnsupportedModifier(m)
            }
            ShortcutBindingError::UnsupportedKey(k) => ComboHotkeyError::UnsupportedKey(k),
        })?;
        let mut down = false;
        let registration = RegisteredHotkey::register(key, move |state| {
            let pressed = state == HotKeyState::Pressed;
            if pressed == down {
                return;
            }
            down = pressed;
            let at = Instant::now();
            route(if pressed {
                ComboHotkeyEvent::Pressed { at }
            } else {
                ComboHotkeyEvent::Released { at }
            });
        })
        .map_err(ComboHotkeyError::RegisterFailed)?;
        Ok(Self {
            _registration: registration,
        })
    }
}
