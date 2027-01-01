use global_hotkey::{
    hotkey::{Code, HotKey, Modifiers},
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
};
use openless_core::{ShortcutBinding, ShortcutBindingError};
use parking_lot::Mutex;
use std::{
    cell::OnceCell,
    collections::HashMap,
    sync::{Arc, LazyLock, Once},
    thread::{self, ThreadId},
};

/// Keeps a workspace observer alive for exactly one shortcut recovery task.
pub struct WakeObserver {
    center: objc2::rc::Retained<objc2::runtime::AnyObject>,
    token: objc2::rc::Retained<objc2::runtime::AnyObject>,
}

// SAFETY: NSNotificationCenter allows registration removal on any thread.
// The opaque token is only used to unregister and the callback is Send + Sync.
unsafe impl Send for WakeObserver {}

impl WakeObserver {
    pub fn install(wake: impl Fn() + Send + Sync + 'static) -> Option<Self> {
        use objc2::{
            msg_send,
            rc::Retained,
            runtime::{AnyClass, AnyObject},
        };
        extern "C" {
            static NSWorkspaceDidWakeNotification: *mut AnyObject;
        }
        let block = block2::RcBlock::new(move |_: *mut AnyObject| wake());
        unsafe {
            let cls = AnyClass::get("NSWorkspace")?;
            let workspace: *mut AnyObject = msg_send![cls, sharedWorkspace];
            if workspace.is_null() {
                return None;
            }
            let center: *mut AnyObject = msg_send![workspace, notificationCenter];
            let center = Retained::retain(center)?;
            let nil = std::ptr::null_mut::<AnyObject>();
            let token: *mut AnyObject = msg_send![&*center,
                addObserverForName: NSWorkspaceDidWakeNotification
                object: nil
                queue: nil
                usingBlock: &*block
            ];
            Some(Self {
                center,
                token: Retained::retain(token)?,
            })
        }
    }
}

impl Drop for WakeObserver {
    fn drop(&mut self) {
        unsafe {
            let _: () = objc2::msg_send![&*self.center, removeObserver: &*self.token];
        }
    }
}

type Route = Arc<Mutex<Box<dyn FnMut(HotKeyState) + Send>>>;
static ROUTES: LazyLock<Mutex<HashMap<u32, Route>>> = LazyLock::new(Default::default);
static HANDLER: Once = Once::new();

thread_local! {
    static MANAGER: OnceCell<GlobalHotKeyManager> = const { OnceCell::new() };
}

pub struct RegisteredHotkey {
    key: HotKey,
    owner: ThreadId,
}

impl RegisteredHotkey {
    pub fn register(
        binding: &ShortcutBinding,
        mut send: impl FnMut(bool) + Send + 'static,
    ) -> Result<Self, String> {
        let key = parse_global_hotkey(binding).map_err(|error| error.to_string())?;
        let mut down = false;
        let route = move |state| {
            let pressed = state == HotKeyState::Pressed;
            if down != pressed {
                down = pressed;
                send(pressed);
            }
        };
        HANDLER.call_once(|| {
            GlobalHotKeyEvent::set_event_handler(Some(|event: GlobalHotKeyEvent| {
                let route = ROUTES.lock().get(&event.id()).cloned();
                if let Some(route) = route {
                    route.lock()(event.state());
                }
            }));
        });
        if ROUTES.lock().contains_key(&key.id()) {
            return Err("Shortcut already in use".into());
        }
        MANAGER.with(|slot| {
            let manager = if let Some(manager) = slot.get() {
                manager
            } else {
                let created = GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
                slot.get_or_init(|| created)
            };
            manager.register(key).map_err(|e| e.to_string())
        })?;
        ROUTES
            .lock()
            .insert(key.id(), Arc::new(Mutex::new(Box::new(route))));
        Ok(Self {
            key,
            owner: thread::current().id(),
        })
    }
}

impl Drop for RegisteredHotkey {
    fn drop(&mut self) {
        if let Some(route) = ROUTES.lock().remove(&self.key.id()) {
            route.lock()(HotKeyState::Released);
        }
        if self.owner != thread::current().id() {
            log::warn!("Shortcut was dropped outside its registration thread");
            return;
        }
        let _ = MANAGER.try_with(|slot| {
            if let Some(manager) = slot.get() {
                if let Err(error) = manager.unregister(self.key) {
                    log::warn!("Unable to unregister shortcut: {error}");
                }
            }
        });
    }
}

fn parse_global_hotkey(binding: &ShortcutBinding) -> Result<HotKey, ShortcutBindingError> {
    let mut mods = Modifiers::empty();
    for raw in &binding.modifiers {
        let tag = normalize_modifier_tag(raw);
        let bit = match tag.as_str() {
            "cmd" | "command" | "super" | "meta" | "win" => Modifiers::SUPER,
            "ctrl" | "control" => Modifiers::CONTROL,
            "alt" | "option" | "opt" => Modifiers::ALT,
            "shift" => Modifiers::SHIFT,
            other => return Err(ShortcutBindingError::UnsupportedModifier(other.to_string())),
        };
        mods |= bit;
    }
    let code = parse_primary(&binding.primary)?;
    let mods = if mods.is_empty() { None } else { Some(mods) };
    Ok(HotKey::new(mods, code))
}

fn normalize_modifier_tag(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

fn parse_primary(raw: &str) -> Result<Code, ShortcutBindingError> {
    let primary = openless_core::canonical_shortcut_primary(raw);
    let trimmed = primary.as_str();
    if trimmed.is_empty() {
        return Err(ShortcutBindingError::UnsupportedKey("(empty)".into()));
    }
    if trimmed.chars().count() == 1 {
        let ch = trimmed.chars().next().unwrap();
        if let Some(code) = char_to_code(ch) {
            return Ok(code);
        }
    }
    let upper = trimmed.to_ascii_uppercase();
    let named = match upper.as_str() {
        "ENTER" => Code::Enter,
        "TAB" => Code::Tab,
        "ESCAPE" => Code::Escape,
        "SPACE" => Code::Space,
        "SCROLLLOCK" => Code::ScrollLock,
        "INSERT" => Code::Insert,
        "MENU" => Code::ContextMenu,
        "BACKSPACE" => Code::Backspace,
        "DELETE" => Code::Delete,
        "HOME" => Code::Home,
        "END" => Code::End,
        "PAGEUP" => Code::PageUp,
        "PAGEDOWN" => Code::PageDown,
        "ARROWUP" => Code::ArrowUp,
        "ARROWDOWN" => Code::ArrowDown,
        "ARROWLEFT" => Code::ArrowLeft,
        "ARROWRIGHT" => Code::ArrowRight,
        "F1" => Code::F1,
        "F2" => Code::F2,
        "F3" => Code::F3,
        "F4" => Code::F4,
        "F5" => Code::F5,
        "F6" => Code::F6,
        "F7" => Code::F7,
        "F8" => Code::F8,
        "F9" => Code::F9,
        "F10" => Code::F10,
        "F11" => Code::F11,
        "F12" => Code::F12,
        "F13" => Code::F13,
        "F14" => Code::F14,
        "F15" => Code::F15,
        "F16" => Code::F16,
        "F17" => Code::F17,
        "F18" => Code::F18,
        "F19" => Code::F19,
        "F20" => Code::F20,
        _ => return Err(ShortcutBindingError::UnsupportedKey(trimmed.to_string())),
    };
    Ok(named)
}

fn char_to_code(ch: char) -> Option<Code> {
    let c = ch.to_ascii_uppercase();
    let code = match c {
        'A' => Code::KeyA,
        'B' => Code::KeyB,
        'C' => Code::KeyC,
        'D' => Code::KeyD,
        'E' => Code::KeyE,
        'F' => Code::KeyF,
        'G' => Code::KeyG,
        'H' => Code::KeyH,
        'I' => Code::KeyI,
        'J' => Code::KeyJ,
        'K' => Code::KeyK,
        'L' => Code::KeyL,
        'M' => Code::KeyM,
        'N' => Code::KeyN,
        'O' => Code::KeyO,
        'P' => Code::KeyP,
        'Q' => Code::KeyQ,
        'R' => Code::KeyR,
        'S' => Code::KeyS,
        'T' => Code::KeyT,
        'U' => Code::KeyU,
        'V' => Code::KeyV,
        'W' => Code::KeyW,
        'X' => Code::KeyX,
        'Y' => Code::KeyY,
        'Z' => Code::KeyZ,
        '0' => Code::Digit0,
        '1' => Code::Digit1,
        '2' => Code::Digit2,
        '3' => Code::Digit3,
        '4' => Code::Digit4,
        '5' => Code::Digit5,
        '6' => Code::Digit6,
        '7' => Code::Digit7,
        '8' => Code::Digit8,
        '9' => Code::Digit9,
        ';' => Code::Semicolon,
        ',' => Code::Comma,
        '.' => Code::Period,
        '/' => Code::Slash,
        '\\' => Code::Backslash,
        '[' => Code::BracketLeft,
        ']' => Code::BracketRight,
        '\'' => Code::Quote,
        '`' => Code::Backquote,
        '-' => Code::Minus,
        '=' => Code::Equal,
        ' ' => Code::Space,
        _ => return None,
    };
    Some(code)
}
