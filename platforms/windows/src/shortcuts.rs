//! Pair physical combo edges inside the existing low-level keyboard hook.
//! A held primary owns its release, even if a different modifier is pressed
//! for translation or the original modifiers were released first.
use openless_core::{canonical_shortcut_primary, ShortcutBinding};
use std::collections::HashMap;

const ALT: u32 = 1;
const CTRL: u32 = 2;
const SHIFT: u32 = 4;
const WIN: u32 = 8;
const NAMES: &[(u32, &str)] = &[
    (0x08, "Backspace"),
    (0x09, "Tab"),
    (0x0d, "Enter"),
    (0x1b, "Escape"),
    (0x20, "Space"),
    (0x21, "PageUp"),
    (0x22, "PageDown"),
    (0x23, "End"),
    (0x24, "Home"),
    (0x25, "ArrowLeft"),
    (0x26, "ArrowUp"),
    (0x27, "ArrowRight"),
    (0x28, "ArrowDown"),
    (0x2d, "Insert"),
    (0x2e, "Delete"),
    (0x5d, "Menu"),
    (0x91, "ScrollLock"),
    (0xba, ";"),
    (0xbb, "="),
    (0xbc, ","),
    (0xbd, "-"),
    (0xbe, "."),
    (0xbf, "/"),
    (0xc0, "`"),
    (0xdb, "["),
    (0xdc, "\\"),
    (0xdd, "]"),
    (0xde, "'"),
];

pub fn primary_from_vk(vk: u32) -> Option<String> {
    match vk {
        0x30..=0x39 | 0x41..=0x5a => Some(char::from(vk as u8).to_string()),
        0x70..=0x83 => Some(format!("F{}", vk - 0x70 + 1)),
        _ => NAMES
            .iter()
            .find(|(key, _)| *key == vk)
            .map(|(_, name)| (*name).into()),
    }
}

fn vk_for_primary(primary: &str) -> Option<u32> {
    let name = canonical_shortcut_primary(primary);
    match name.as_bytes() {
        [ch] if ch.is_ascii_alphanumeric() => Some(u32::from(ch.to_ascii_uppercase())),
        [b'f', ..] if name.len() > 1 => name[1..]
            .parse::<u32>()
            .ok()
            .filter(|key| (1..=20).contains(key))
            .map(|key| 0x70 + key - 1),
        _ => NAMES
            .iter()
            .find(|(_, label)| label.eq_ignore_ascii_case(&name))
            .map(|(vk, _)| *vk),
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct Chord {
    vk: u32,
    modifiers: u32,
}

impl Chord {
    fn parse(binding: &ShortcutBinding) -> Result<Self, String> {
        let vk = vk_for_primary(&binding.primary)
            .ok_or_else(|| format!("Unsupported shortcut key {}", binding.primary))?;
        let mut modifiers = 0;
        for modifier in &binding.modifiers {
            modifiers |= match modifier.trim().to_ascii_lowercase().as_str() {
                "cmd" | "command" | "ctrl" | "control" => CTRL,
                "super" | "win" | "meta" => WIN,
                "alt" | "option" | "opt" => ALT,
                "shift" => SHIFT,
                _ => return Err(format!("Unsupported shortcut modifier {modifier}")),
            };
        }
        Ok(Self { vk, modifiers })
    }
}

#[derive(Default)]
struct Routes {
    held: HashMap<u32, Chord>,
    actions: HashMap<Chord, Box<dyn FnMut(bool) + Send>>,
}

impl Routes {
    fn dispatch(&mut self, vk: u32, down: bool, modifiers: u32, key_already_down: bool) -> bool {
        if !down {
            if let Some(chord) = self.held.remove(&vk) {
                if let Some(action) = self.actions.get_mut(&chord) {
                    action(false);
                }
                return true;
            }
            return false;
        }
        if self.held.contains_key(&vk) {
            return true;
        }
        // Changing modifiers during a passed-through key's auto-repeat must not
        // start a shortcut, while a dropped keyup (e.g. Win+L) leaves the async
        // state clear after unlock so the next fresh chord fires immediately.
        if key_already_down {
            return false;
        }
        let chord = Chord { vk, modifiers };
        if let Some(action) = self.actions.get_mut(&chord) {
            self.held.insert(vk, chord);
            action(true);
            true
        } else {
            false
        }
    }

    fn remove(&mut self, chord: Chord) {
        if self.held.get(&chord.vk) == Some(&chord) {
            self.dispatch(chord.vk, false, 0, false);
        }
        self.actions.remove(&chord);
    }
}

#[cfg(windows)]
pub use native::{dispatch_physical, RegisteredHotkey};

#[cfg(windows)]
mod native {
    use super::*;
    use std::sync::{LazyLock, Mutex};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT,
        VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };

    static ROUTES: LazyLock<Mutex<Routes>> = LazyLock::new(Default::default);

    pub struct RegisteredHotkey(Chord);

    impl RegisteredHotkey {
        /// The handler only enqueues an edge. Never perform device or UI work
        /// in this callback: it runs on the existing WH_KEYBOARD_LL thread.
        pub fn register(
            binding: &ShortcutBinding,
            send: impl FnMut(bool) + Send + 'static,
        ) -> Result<Self, String> {
            let chord = Chord::parse(binding)?;
            // Probe Windows reservations synchronously on one thread. Retaining
            // RegisterHotKey would also consume injected input. Only the physical
            // hook below may route an OpenLess action.
            const PROBE_ID: i32 = 0x4f4c;
            // SAFETY: None targets this thread's queue. There are no borrowed handles.
            unsafe {
                RegisterHotKey(
                    None,
                    PROBE_ID,
                    HOT_KEY_MODIFIERS(chord.modifiers) | MOD_NOREPEAT,
                    chord.vk,
                )
                .map_err(|e| e.to_string())?;
                UnregisterHotKey(None, PROBE_ID).map_err(|e| e.to_string())?;
            }
            let mut routes = ROUTES.lock().unwrap_or_else(|e| e.into_inner());
            if routes.actions.contains_key(&chord) {
                return Err("Shortcut already in use".into());
            }
            routes.actions.insert(chord, Box::new(send));
            Ok(Self(chord))
        }
    }

    impl Drop for RegisteredHotkey {
        fn drop(&mut self) {
            ROUTES
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(self.0);
        }
    }

    pub fn dispatch_physical(vk: u32, down: bool) -> bool {
        let mut routes = ROUTES.lock().unwrap_or_else(|e| e.into_inner());
        if !routes.actions.keys().any(|key| key.vk == vk) {
            return false;
        }
        let mut modifiers = 0;
        let mut key_already_down = false;
        if down && !routes.held.contains_key(&vk) {
            // SAFETY: sample the async high bit before this callback returns so
            // repeats of a passed-through press are ignored without retaining
            // stale state across dropped keyups such as Win+L.
            key_already_down = unsafe { GetAsyncKeyState(vk as i32) } < 0;
            if !key_already_down {
                for (key, bit) in [
                    (VK_CONTROL, CTRL),
                    (VK_MENU, ALT),
                    (VK_SHIFT, SHIFT),
                    (VK_LWIN, WIN),
                    (VK_RWIN, WIN),
                ] {
                    // SAFETY: only the current high bit of the other keys is relevant.
                    if unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0 {
                        modifiers |= bit;
                    }
                }
            }
        }
        routes.dispatch(vk, down, modifiers, key_already_down)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn all_primary_names_round_trip() {
        for vk in 0..=255 {
            if let Some(name) = primary_from_vk(vk) {
                assert_eq!(vk_for_primary(&name), Some(vk), "{name}");
            }
        }
    }

    #[test]
    fn hold_release_belongs_to_f13_even_after_a_translation_modifier() {
        let mut routes = Routes::default();
        let chord = Chord::parse(&ShortcutBinding {
            primary: "F13".into(),
            modifiers: vec![],
        })
        .unwrap();
        let (tx, rx) = channel();
        routes
            .actions
            .insert(chord, Box::new(move |value| tx.send(value).unwrap()));
        assert!(routes.dispatch(0x7c, true, 0, false));
        assert!(!routes.dispatch(0xa3, true, 0, false));
        assert!(routes.dispatch(0x7c, true, CTRL, true));
        assert!(!routes.dispatch(0xa3, false, CTRL, false));
        assert!(routes.dispatch(0x7c, false, 0, false));
        assert!(!routes.dispatch(0x7c, false, 0, false));
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [true, false]);
    }

    #[test]
    fn a_repeat_cannot_activate_a_chord_and_removal_settles_a_held_press() {
        let mut routes = Routes::default();
        let chord = Chord::parse(&ShortcutBinding {
            primary: "d".into(),
            modifiers: vec!["Cmd".into()],
        })
        .unwrap();
        let (tx, rx) = channel();
        routes
            .actions
            .insert(chord, Box::new(move |value| tx.send(value).unwrap()));
        assert!(!routes.dispatch(chord.vk, true, 0, false));
        assert!(!routes.dispatch(chord.vk, true, CTRL, true));
        assert!(!routes.dispatch(chord.vk, false, CTRL, false));
        assert!(routes.dispatch(chord.vk, true, CTRL, false));
        assert!(routes.dispatch(chord.vk, true, 0, true));
        routes.remove(chord);
        assert!(!routes.dispatch(chord.vk, false, 0, false));
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [true, false]);
    }

    #[test]
    fn dropped_keyup_after_win_l_does_not_block_next_ctrl_shift_l() {
        let mut routes = Routes::default();
        let chord = Chord::parse(&ShortcutBinding {
            primary: "L".into(),
            modifiers: vec!["Ctrl".into(), "Shift".into()],
        })
        .unwrap();
        let (tx, rx) = channel();
        routes
            .actions
            .insert(chord, Box::new(move |value| tx.send(value).unwrap()));
        assert!(!routes.dispatch(chord.vk, true, WIN, false));
        assert!(routes.dispatch(chord.vk, true, CTRL | SHIFT, false));
        assert!(routes.dispatch(chord.vk, true, CTRL | SHIFT, true));
        assert!(routes.dispatch(chord.vk, false, CTRL | SHIFT, false));
        assert!(!routes.dispatch(chord.vk, false, 0, false));
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [true, false]);
    }
}
