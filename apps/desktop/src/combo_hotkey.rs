use crate::types::ShortcutBinding;
#[cfg(target_os = "macos")]
use openless_macos::shortcuts::RegisteredHotkey;
#[cfg(windows)]
pub(crate) use openless_windows::shortcuts::dispatch_physical;
#[cfg(windows)]
use openless_windows::shortcuts::RegisteredHotkey;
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
        // OS callbacks only submit physical edges. Each binding has one
        // ordered receiver, so events from the same press cannot overtake.
        let (tx, rx) = async_channel::unbounded();
        let registration = RegisteredHotkey::register(binding, move |pressed| {
            let at = Instant::now();
            let edge = if pressed {
                ComboHotkeyEvent::Pressed { at }
            } else {
                ComboHotkeyEvent::Released { at }
            };
            let _ = tx.try_send(edge);
        })
        .map_err(ComboHotkeyError::RegisterFailed)?;
        crate::desktop_host::runtime::spawn(async move {
            while let Ok(event) = rx.recv().await {
                route(event);
            }
        });
        Ok(Self {
            _registration: registration,
        })
    }
}
