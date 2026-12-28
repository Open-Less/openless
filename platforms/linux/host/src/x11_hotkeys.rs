#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet, VecDeque};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use openless_core::shared_types::{HotkeyInstallError, ShortcutBinding};
use openless_core::{HotkeyRuntimeTarget, UserPreferences};
use x11rb::connection::Connection;
use x11rb::errors::{ConnectionError, ReplyError};
use x11rb::protocol::xinput::{self, ConnectionExt as _};
use x11rb::protocol::xkb::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{self, ConnectionExt as _, GrabMode, ModMask};
use x11rb::protocol::{ErrorKind, Event};
use x11rb::rust_connection::RustConnection;

use crate::LinuxHotkeyEvent;

const MOD_SHIFT: u32 = 1;
const MOD_CTRL: u32 = 4;
const MOD_ALT: u32 = 8;
const MOD_SUPER: u32 = 64;
const MODIFIER_RELEVANT_MASK: u32 = MOD_SHIFT | MOD_CTRL | MOD_ALT | MOD_SUPER;

const REPEAT_COALESCE_WINDOW: Duration = Duration::from_millis(8);
const HELD_KEYMAP_WATCHDOG: Duration = Duration::from_secs(2);
const STARTUP_TIMEOUT: Duration = Duration::from_secs(2);
const POLL_IDLE_TIMEOUT_MS: libc::c_int = 250;

const XK_SHIFT_L: u32 = 0xffe1;
const XK_SHIFT_R: u32 = 0xffe2;
const XK_CONTROL_L: u32 = 0xffe3;
const XK_CONTROL_R: u32 = 0xffe4;
const XK_ALT_L: u32 = 0xffe9;
const XK_ALT_R: u32 = 0xffea;
const XK_SUPER_L: u32 = 0xffeb;
const XK_SUPER_R: u32 = 0xffec;
const XK_ISO_LEVEL3_SHIFT: u32 = 0xfe03;
const XK_NUM_LOCK: u32 = 0xff7f;
const XK_RETURN: u32 = 0xff0d;

pub fn should_enable_x11_fallback(
    wayland_display: Option<&str>,
    x11_display: Option<&str>,
    fcitx5_ready: bool,
) -> bool {
    should_enable_x11_env(wayland_display, None, None, x11_display, fcitx5_ready)
}

fn should_enable_x11_env(
    wayland_display: Option<&str>,
    wayland_socket: Option<&str>,
    session_type: Option<&str>,
    x11_display: Option<&str>,
    fcitx5_ready: bool,
) -> bool {
    let present = |v: Option<&str>| v.is_some_and(|s| !s.trim().is_empty());
    if fcitx5_ready || present(wayland_display) || present(wayland_socket) {
        return false;
    }
    if let Some(kind) = session_type.map(str::trim).filter(|s| !s.is_empty()) {
        if !kind.eq_ignore_ascii_case("x11") {
            return false;
        }
    }
    present(x11_display)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum X11Action {
    Dictation,
    Qa,
    QuickNote,
    Selection,
    Translation,
    SwitchStyle,
    SkipAuto,
    OpenApp,
    RecordingEnterFinish,
    StylePack(u32, u32),
}

impl X11Action {
    fn press(self, press_id: u64, symbol: u32, states: u32, at: Instant) -> LinuxHotkeyEvent {
        match self {
            Self::Dictation => LinuxHotkeyEvent::DictationPressed {
                symbol,
                states,
                press_id,
                at,
            },
            Self::Qa => LinuxHotkeyEvent::QaPressed,
            Self::QuickNote => LinuxHotkeyEvent::QuickNotePressed,
            Self::Selection => LinuxHotkeyEvent::SelectionPolishPressed,
            Self::Translation => LinuxHotkeyEvent::TranslationPressed {
                at,
                symbol,
                states,
                pressed: true,
            },
            Self::SwitchStyle => LinuxHotkeyEvent::SwitchStylePressed,
            Self::SkipAuto => LinuxHotkeyEvent::SkipAutoStylePressed,
            Self::OpenApp => LinuxHotkeyEvent::OpenAppPressed,
            Self::RecordingEnterFinish => LinuxHotkeyEvent::RecordingEnterFinish,
            Self::StylePack(sym, st) => LinuxHotkeyEvent::StylePackPressed {
                symbol: sym,
                states: st,
            },
        }
    }

    fn release(
        self,
        press_id: u64,
        symbol: u32,
        states: u32,
        at: Instant,
    ) -> Option<LinuxHotkeyEvent> {
        match self {
            Self::Dictation => Some(LinuxHotkeyEvent::DictationReleased {
                symbol,
                states,
                press_id,
                at,
            }),
            Self::Translation => Some(LinuxHotkeyEvent::TranslationPressed {
                at,
                symbol,
                states,
                pressed: false,
            }),
            _ => None,
        }
    }

    fn fires_on_bare_release_only(self) -> bool {
        !matches!(self, Self::Dictation | Self::Translation)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Spec {
    symbol: u32,
    states: u32,
    action: X11Action,
}

#[derive(Default)]
struct CollectedSpecs {
    grabs: Vec<(String, Spec)>,
    bares: Vec<(String, &'static [u32], Spec)>,
    unsupported: Vec<String>,
}

fn bare_modifier_keysyms(binding: &ShortcutBinding) -> Option<(u32, &'static [u32])> {
    if !binding.modifiers.is_empty() {
        return None;
    }
    match binding.primary.trim().to_ascii_lowercase().as_str() {
        "shift" => Some((XK_SHIFT_L, &[XK_SHIFT_L, XK_SHIFT_R])),
        "control" | "ctrl" => Some((XK_CONTROL_L, &[XK_CONTROL_L, XK_CONTROL_R])),
        "alt" | "option" | "opt" => Some((XK_ALT_L, &[XK_ALT_L, XK_ALT_R])),
        "super" | "meta" | "win" | "cmd" | "command" => {
            Some((XK_SUPER_L, &[XK_SUPER_L, XK_SUPER_R]))
        }
        _ => match crate::settings::shortcut_to_raw(binding).ok()?.0 {
            XK_SHIFT_L => Some((XK_SHIFT_L, &[XK_SHIFT_L])),
            XK_SHIFT_R => Some((XK_SHIFT_R, &[XK_SHIFT_R])),
            XK_CONTROL_L => Some((XK_CONTROL_L, &[XK_CONTROL_L])),
            XK_CONTROL_R => Some((XK_CONTROL_R, &[XK_CONTROL_R])),
            XK_ALT_L => Some((XK_ALT_L, &[XK_ALT_L])),
            XK_ALT_R => Some((XK_ALT_R, &[XK_ALT_R])),
            XK_SUPER_L => Some((XK_SUPER_L, &[XK_SUPER_L])),
            XK_SUPER_R => Some((XK_SUPER_R, &[XK_SUPER_R])),
            _ => None,
        },
    }
}

fn collect_specs(target: &HotkeyRuntimeTarget) -> CollectedSpecs {
    let mut out = CollectedSpecs::default();
    let mut push = |name: &str, binding: &ShortcutBinding, action: X11Action| {
        if binding.primary.is_empty() {
            return;
        }
        let label = format!(
            "{name} ({})",
            crate::settings::shortcut_display_label(binding)
        );
        if crate::settings::is_bare_modifier_binding(binding) {
            if let Some((symbol, keysyms)) = bare_modifier_keysyms(binding) {
                let action = match action {
                    X11Action::StylePack(_, _) => X11Action::StylePack(symbol, 0),
                    other => other,
                };
                out.bares.push((
                    label,
                    keysyms,
                    Spec {
                        symbol,
                        states: 0,
                        action,
                    },
                ));
            } else {
                out.unsupported.push(label);
            }
            return;
        }
        match crate::settings::shortcut_to_raw(binding) {
            Ok((symbol, raw_states)) if symbol != 0 => {
                let states = raw_states & MODIFIER_RELEVANT_MASK;
                let action = match action {
                    X11Action::StylePack(_, _) => X11Action::StylePack(symbol, raw_states),
                    other => other,
                };
                out.grabs.push((
                    label,
                    Spec {
                        symbol,
                        states,
                        action,
                    },
                ));
            }
            _ => out.unsupported.push(label),
        }
    };

    push("dictation", &target.dictation, X11Action::Dictation);
    if let Some(b) = &target.qa {
        push("qa", b, X11Action::Qa);
    }
    if let Some(b) = &target.quick_note {
        push("quick_note", b, X11Action::QuickNote);
    }
    if let Some(b) = &target.selection_polish {
        push("selection_polish", b, X11Action::Selection);
    }
    push("translation", &target.translation, X11Action::Translation);
    if let Some(b) = &target.switch_style {
        push("switch_style", b, X11Action::SwitchStyle);
    }
    push(
        "skip_auto_style",
        &target.skip_auto_style,
        X11Action::SkipAuto,
    );
    if let Some(b) = &target.open_app {
        push("open_app", b, X11Action::OpenApp);
    }
    for pack in &target.style_packs {
        push(
            &format!("style_pack:{}", pack.pack_id),
            &pack.binding,
            X11Action::StylePack(0, 0),
        );
    }
    out
}

#[derive(Debug, Default)]
struct KeyMap {
    primary_by_sym: HashMap<u32, Vec<u8>>,
    fallback_by_sym: HashMap<u32, Vec<u8>>,
    modifier_keycodes: HashSet<u8>,
    modifier_bits: HashMap<u8, u16>,
    alt_mask: u16,
    super_mask: u16,
    num_lock_mask: u16,
    level3_mask: u16,
}

impl KeyMap {
    fn load(conn: &RustConnection) -> Result<Self, ConnectionError> {
        let (min_kc, max_kc) = (conn.setup().min_keycode, conn.setup().max_keycode);
        if max_kc < min_kc {
            return Ok(Self::from_x11_tables(0, 0, &[], &[]));
        }
        let kb = conn
            .get_keyboard_mapping(min_kc, max_kc - min_kc + 1)?
            .reply()
            .map_err(reply_to_conn)?;
        let mm = conn
            .get_modifier_mapping()?
            .reply()
            .map_err(reply_to_conn)?;
        Ok(Self::from_x11_tables(
            min_kc,
            kb.keysyms_per_keycode,
            &kb.keysyms,
            &mm.keycodes,
        ))
    }

    fn from_x11_tables(min_kc: u8, per_kc: u8, keysyms: &[u32], modmap: &[u8]) -> Self {
        let mut primary_by_sym: HashMap<u32, Vec<u8>> = HashMap::new();
        let mut fallback_by_sym: HashMap<u32, Vec<u8>> = HashMap::new();
        let mut modifier_keycodes = HashSet::new();
        let mut primary_mod_syms = Vec::new();
        let per = usize::from(per_kc);
        if per > 0 {
            for (idx, row) in keysyms.chunks_exact(per).enumerate() {
                let Some(kc) = u8::try_from(idx).ok().and_then(|o| min_kc.checked_add(o)) else {
                    break;
                };
                if row[0] != 0 {
                    primary_by_sym.entry(row[0]).or_default().push(kc);
                    if matches!(row[0], 0xffe1..=0xffe4 | 0xffe7..=0xffee | XK_ISO_LEVEL3_SHIFT) {
                        modifier_keycodes.insert(kc);
                        primary_mod_syms.push((kc, row[0]));
                    }
                }
                for &sym in &row[1..] {
                    if sym != 0 {
                        let list = fallback_by_sym.entry(sym).or_default();
                        if !list.contains(&kc) {
                            list.push(kc);
                        }
                    }
                }
            }
        }

        let kc_has = |kc: u8, targets: &[u32]| {
            per > 0
                && kc >= min_kc
                && keysyms
                    .get(usize::from(kc - min_kc) * per..usize::from(kc - min_kc) * per + per)
                    .is_some_and(|row| row.iter().any(|s| targets.contains(s)))
        };
        let (mut alt, mut sup, mut num, mut level3) = (None, None, None, None);
        let per_mod = modmap.len() / 8;
        for row_idx in 3..8usize {
            let bit = 1u16 << row_idx;
            for &kc in modmap
                .get(row_idx * per_mod..(row_idx + 1) * per_mod)
                .unwrap_or(&[])
            {
                if kc == 0 {
                    continue;
                }
                if kc_has(kc, &[XK_ALT_L, XK_ALT_R]) {
                    alt.get_or_insert(bit);
                }
                if kc_has(kc, &[XK_SUPER_L, XK_SUPER_R]) {
                    sup.get_or_insert(bit);
                }
                if kc_has(kc, &[XK_NUM_LOCK]) {
                    num.get_or_insert(bit);
                }
                if kc_has(kc, &[XK_ISO_LEVEL3_SHIFT]) {
                    level3.get_or_insert(bit);
                }
            }
        }
        let alt_mask = alt.unwrap_or_else(|| u16::from(ModMask::M1));
        let super_mask = sup.unwrap_or_else(|| u16::from(ModMask::M4));
        let num_lock_mask = num.unwrap_or_else(|| {
            let m2 = u16::from(ModMask::M2);
            if alt_mask == m2 || super_mask == m2 {
                0
            } else {
                m2
            }
        });
        let level3_mask = level3
            .filter(|&bit| bit != num_lock_mask)
            .unwrap_or_else(|| {
                let m5 = u16::from(ModMask::M5);
                if alt_mask == m5 || super_mask == m5 || num_lock_mask == m5 {
                    0
                } else {
                    m5
                }
            });
        let tracked_rows = u16::from(ModMask::SHIFT)
            | u16::from(ModMask::CONTROL)
            | alt_mask
            | super_mask
            | level3_mask;
        let mut modifier_bits: HashMap<u8, u16> = HashMap::new();
        for row_idx in 0..8usize {
            let bit = 1u16 << row_idx;
            if tracked_rows & bit == 0 {
                continue;
            }
            for &kc in modmap
                .get(row_idx * per_mod..(row_idx + 1) * per_mod)
                .unwrap_or(&[])
            {
                if kc != 0 {
                    modifier_keycodes.insert(kc);
                    *modifier_bits.entry(kc).or_default() |= bit;
                }
            }
        }
        for (kc, sym) in primary_mod_syms {
            let fallback = match sym {
                XK_SHIFT_L | XK_SHIFT_R => u16::from(ModMask::SHIFT),
                XK_CONTROL_L | XK_CONTROL_R => u16::from(ModMask::CONTROL),
                XK_ALT_L | XK_ALT_R | 0xffe7 | 0xffe8 => alt_mask,
                XK_SUPER_L | XK_SUPER_R => super_mask,
                XK_ISO_LEVEL3_SHIFT => level3_mask,
                _ => 0,
            };
            if fallback != 0 {
                modifier_bits.entry(kc).or_insert(fallback);
            }
        }
        Self {
            primary_by_sym,
            fallback_by_sym,
            modifier_keycodes,
            modifier_bits,
            alt_mask,
            super_mask,
            num_lock_mask,
            level3_mask,
        }
    }

    fn keycodes_for_keysym(&self, sym: u32) -> Vec<u8> {
        if let Some(codes) = self.primary_by_sym.get(&sym) {
            return codes.clone();
        }
        if (u32::from(b'a')..=u32::from(b'z')).contains(&sym) {
            if let Some(codes) = self.primary_by_sym.get(&(sym - 32)) {
                return codes.clone();
            }
        }
        if sym == XK_ALT_R {
            if let Some(codes) = self.primary_by_sym.get(&XK_ISO_LEVEL3_SHIFT) {
                return codes.clone();
            }
        }
        self.fallback_by_sym.get(&sym).cloned().unwrap_or_default()
    }

    fn mod_pairs(&self) -> [(u32, u16); 4] {
        [
            (MOD_SHIFT, u16::from(ModMask::SHIFT)),
            (MOD_CTRL, u16::from(ModMask::CONTROL)),
            (MOD_ALT, self.alt_mask),
            (MOD_SUPER, self.super_mask),
        ]
    }

    fn canonical_to_x11_mods(&self, states: u32) -> ModMask {
        let bits =
            self.mod_pairs().into_iter().fold(
                0u16,
                |acc, (c, x)| if states & c != 0 { acc | x } else { acc },
            );
        ModMask::from(bits)
    }

    fn x11_state_to_canonical(&self, state: u16) -> u32 {
        self.mod_pairs().into_iter().fold(0u32, |acc, (c, x)| {
            if x != 0 && state & x != 0 {
                acc | c
            } else {
                acc
            }
        })
    }

    fn tracked_x11_mod_mask(&self) -> u16 {
        u16::from(ModMask::SHIFT)
            | u16::from(ModMask::CONTROL)
            | self.alt_mask
            | self.super_mask
            | self.level3_mask
    }

    fn modifier_bits_for_keycode(&self, keycode: u8) -> u16 {
        self.modifier_bits.get(&keycode).copied().unwrap_or(0)
    }

    fn ignored_lock_masks(&self) -> Vec<ModMask> {
        let (lock, num) = (u16::from(ModMask::LOCK), self.num_lock_mask);
        if num != 0 && num != lock {
            vec![
                ModMask::from(0u16),
                ModMask::from(lock),
                ModMask::from(num),
                ModMask::from(lock | num),
            ]
        } else {
            vec![ModMask::from(0u16), ModMask::from(lock)]
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EventSource {
    CoreGrab,
    Xi2Raw,
}

#[derive(Clone, Copy, Debug)]
struct Held {
    press_id: u64,
    spec: Spec,
    combined: bool,
}

#[derive(Clone, Copy, Debug)]
struct PendingRelease {
    source: EventSource,
    keycode: u8,
    x11_time: u32,
    deadline: Instant,
    at: Instant,
}

fn keymap_is_down(keymap_bits: &[u8; 32], keycode: u8) -> bool {
    keymap_bits[usize::from(keycode / 8)] & (1u8 << (keycode % 8)) != 0
}

#[derive(Default)]
struct HotkeyEngine {
    grab_lookup: HashMap<(u8, u32), Spec>,
    grab_held: HashMap<u8, Held>,
    bare_lookup: HashMap<u8, Spec>,
    bare_held: HashMap<u8, Held>,
    modifier_keycodes: HashSet<u8>,
    held_modifiers: HashSet<u8>,
    pending: Vec<PendingRelease>,
}

impl HotkeyEngine {
    fn reset_bindings(&mut self, modifier_keycodes: &HashSet<u8>) {
        self.grab_lookup.clear();
        self.bare_lookup.clear();
        self.grab_held.clear();
        self.bare_held.clear();
        self.held_modifiers.clear();
        self.pending.clear();
        self.modifier_keycodes = modifier_keycodes.clone();
    }

    fn seed_held_modifiers(&mut self, keymap_bits: &[u8; 32]) {
        self.held_modifiers.clear();
        for &kc in &self.modifier_keycodes {
            if keymap_is_down(keymap_bits, kc) {
                self.held_modifiers.insert(kc);
            }
        }
    }

    fn has_pending_release(&self, source: EventSource, keycode: u8) -> bool {
        self.pending
            .iter()
            .any(|p| p.source == source && p.keycode == keycode)
    }

    fn has_unpending_grab_held(&self) -> bool {
        self.grab_held
            .keys()
            .any(|&kc| !self.has_pending_release(EventSource::CoreGrab, kc))
    }

    fn has_unpending_held(&self) -> bool {
        self.has_unpending_grab_held()
            || self
                .bare_held
                .keys()
                .any(|&kc| !self.has_pending_release(EventSource::Xi2Raw, kc))
    }

    fn expected_active_mod_mask(&self, keymap: &KeyMap) -> (u16, bool) {
        let mut mask = 0u16;
        let mut has_unmapped = false;
        for &kc in &self.held_modifiers {
            if self.has_pending_release(EventSource::Xi2Raw, kc) {
                continue;
            }
            let bits = keymap.modifier_bits_for_keycode(kc);
            if bits == 0 {
                has_unmapped = true;
            } else {
                mask |= bits;
            }
        }
        (mask, has_unmapped)
    }

    fn needs_keymap_sync_for_base_mods(
        &self,
        keymap: &KeyMap,
        xi2_subscribed: bool,
        raw_base_mods: u16,
    ) -> bool {
        if self.has_unpending_grab_held() {
            return true;
        }
        if !xi2_subscribed && self.bare_held.is_empty() && self.held_modifiers.is_empty() {
            return false;
        }
        let actual = raw_base_mods & keymap.tracked_x11_mod_mask();
        let (expected, has_unmapped) = self.expected_active_mod_mask(keymap);
        has_unmapped || actual != expected
    }

    fn cancel_and_release_held(held: Held, now: Instant, out: &mut Vec<LinuxHotkeyEvent>) {
        if held.spec.action == X11Action::Translation {
            if !held.combined {
                out.push(LinuxHotkeyEvent::TranslationPressed {
                    symbol: 0,
                    states: 0,
                    pressed: false,
                    at: now,
                });
            }
            return;
        }
        if held.spec.action == X11Action::Dictation && !held.combined {
            out.push(LinuxHotkeyEvent::DictationCombined {
                symbol: 0,
                states: 0,
                press_id: held.press_id,
                at: now,
            });
        }
        if let Some(ev) =
            held.spec
                .action
                .release(held.press_id, held.spec.symbol, held.spec.states, now)
        {
            out.push(ev);
        }
    }

    fn reconcile_physical_keymap(
        &mut self,
        keymap_bits: &[u8; 32],
        sync_modifiers: bool,
        now: Instant,
        out: &mut Vec<LinuxHotkeyEvent>,
    ) {
        let stale_grabs: Vec<u8> = self
            .grab_held
            .keys()
            .copied()
            .filter(|&kc| {
                !keymap_is_down(keymap_bits, kc)
                    && !self.has_pending_release(EventSource::CoreGrab, kc)
            })
            .collect();
        for kc in stale_grabs {
            if let Some(held) = self.grab_held.remove(&kc) {
                Self::cancel_and_release_held(held, now, out);
            }
        }

        let stale_bares: Vec<u8> = self
            .bare_held
            .keys()
            .copied()
            .filter(|&kc| {
                !keymap_is_down(keymap_bits, kc)
                    && !self.has_pending_release(EventSource::Xi2Raw, kc)
            })
            .collect();
        for kc in stale_bares {
            if let Some(held) = self.bare_held.remove(&kc) {
                Self::cancel_and_release_held(held, now, out);
            }
        }

        if sync_modifiers {
            let pending = &self.pending;
            self.held_modifiers.retain(|&kc| {
                keymap_is_down(keymap_bits, kc)
                    || pending
                        .iter()
                        .any(|p| p.source == EventSource::Xi2Raw && p.keycode == kc)
            });
            for &kc in &self.modifier_keycodes {
                if keymap_is_down(keymap_bits, kc) {
                    self.held_modifiers.insert(kc);
                }
            }
        } else {
            self.held_modifiers.clear();
        }
    }

    fn on_core_key_press(
        &mut self,
        keycode: u8,
        mods: u32,
        x11_time: u32,
        now: Instant,
        out: &mut Vec<LinuxHotkeyEvent>,
    ) {
        if self.cancel_pending_repeat(EventSource::CoreGrab, keycode, x11_time, false) {
            return;
        }
        self.flush_pending(|p| p.source == EventSource::CoreGrab, out);
        if self.grab_held.contains_key(&keycode) {
            return;
        }
        self.flush_pending(
            |p| p.source == EventSource::Xi2Raw && p.keycode != keycode,
            out,
        );
        self.mark_bare_combined(keycode, None, now, out);
        if let Some(&spec) = self.grab_lookup.get(&(keycode, mods)) {
            let press_id = crate::hotkeys::next_press_id();
            self.grab_held.insert(
                keycode,
                Held {
                    press_id,
                    spec,
                    combined: false,
                },
            );
            out.push(spec.action.press(press_id, spec.symbol, spec.states, now));
        }
    }

    fn on_core_key_release(&mut self, keycode: u8, x11_time: u32, now: Instant) {
        // Coalesce repeated edges of this physical press only once.
        if !self.grab_held.contains_key(&keycode)
            || self.has_pending_release(EventSource::CoreGrab, keycode)
        {
            return;
        }
        self.pending.push(PendingRelease {
            source: EventSource::CoreGrab,
            keycode,
            x11_time,
            deadline: now + REPEAT_COALESCE_WINDOW,
            at: now,
        });
    }

    fn on_raw_key_press(
        &mut self,
        keycode: u8,
        is_repeat: bool,
        x11_time: u32,
        now: Instant,
        out: &mut Vec<LinuxHotkeyEvent>,
    ) {
        if self.cancel_pending_repeat(EventSource::Xi2Raw, keycode, x11_time, is_repeat) {
            return;
        }
        if is_repeat || self.bare_held.contains_key(&keycode) {
            return;
        }
        self.flush_pending(|p| p.source == EventSource::Xi2Raw, out);

        let bare_spec = self.bare_lookup.get(&keycode).copied();
        self.mark_bare_combined(keycode, bare_spec.map(|s| s.action), now, out);

        let other_mod_held = self.held_modifiers.iter().any(|&m| m != keycode);
        if self.modifier_keycodes.contains(&keycode) {
            self.held_modifiers.insert(keycode);
        }
        let Some(spec) = bare_spec else { return };
        let allowed = !other_mod_held
            || (spec.action == X11Action::Translation
                && self.held_modifiers.iter().all(|&m| {
                    m == keycode
                        || self
                            .bare_held
                            .get(&m)
                            .is_some_and(|h| h.spec.action == X11Action::Dictation && !h.combined)
                }));
        if !allowed {
            return;
        }

        let press_id = crate::hotkeys::next_press_id();
        if !spec.action.fires_on_bare_release_only() {
            out.push(spec.action.press(press_id, spec.symbol, 0, now));
        }
        self.bare_held.insert(
            keycode,
            Held {
                press_id,
                spec,
                combined: false,
            },
        );
    }

    fn on_raw_key_release(
        &mut self,
        keycode: u8,
        x11_time: u32,
        now: Instant,
        out: &mut Vec<LinuxHotkeyEvent>,
    ) {
        if self.bare_held.contains_key(&keycode) {
            self.flush_pending(
                |p| p.source == EventSource::Xi2Raw && p.keycode == keycode,
                out,
            );
            self.pending.push(PendingRelease {
                source: EventSource::Xi2Raw,
                keycode,
                x11_time,
                deadline: now + REPEAT_COALESCE_WINDOW,
                at: now,
            });
            return;
        }
        self.held_modifiers.remove(&keycode);
    }

    fn flush_expired(&mut self, now: Instant, out: &mut Vec<LinuxHotkeyEvent>) {
        self.flush_pending(|p| now >= p.deadline, out);
    }

    fn next_deadline(&self) -> Option<Instant> {
        self.pending.iter().map(|p| p.deadline).min()
    }

    fn release_all_held(
        &mut self,
        cancel_active: bool,
        now: Instant,
        out: &mut Vec<LinuxHotkeyEvent>,
    ) {
        self.flush_pending(|_| true, out);
        for (_, held) in self.grab_held.drain().chain(self.bare_held.drain()) {
            if cancel_active {
                Self::cancel_and_release_held(held, now, out);
            } else if let Some(ev) =
                held.spec
                    .action
                    .release(held.press_id, held.spec.symbol, held.spec.states, now)
            {
                out.push(ev);
            }
        }
        self.held_modifiers.clear();
    }

    fn cancel_pending_repeat(
        &mut self,
        source: EventSource,
        keycode: u8,
        x11_time: u32,
        is_repeat: bool,
    ) -> bool {
        if let Some(pos) = self.pending.iter().position(|p| {
            p.source == source && p.keycode == keycode && (is_repeat || p.x11_time == x11_time)
        }) {
            self.pending.remove(pos);
            return true;
        }
        false
    }

    fn flush_pending(
        &mut self,
        mut pred: impl FnMut(&PendingRelease) -> bool,
        out: &mut Vec<LinuxHotkeyEvent>,
    ) {
        let mut idx = 0;
        while idx < self.pending.len() {
            if pred(&self.pending[idx]) {
                let item = self.pending.remove(idx);
                self.commit_release(item.source, item.keycode, item.at, out);
            } else {
                idx += 1;
            }
        }
    }

    fn mark_bare_combined(
        &mut self,
        keycode: u8,
        pressed_bare: Option<X11Action>,
        now: Instant,
        out: &mut Vec<LinuxHotkeyEvent>,
    ) {
        for (&held_code, held) in &mut self.bare_held {
            if held_code == keycode
                || (held.spec.action == X11Action::Dictation
                    && pressed_bare == Some(X11Action::Translation))
            {
                continue;
            }
            if !held.combined {
                held.combined = true;
                if held.spec.action == X11Action::Translation {
                    out.push(LinuxHotkeyEvent::TranslationPressed {
                        symbol: 0,
                        states: 0,
                        pressed: false,
                        at: now,
                    });
                } else if held.spec.action == X11Action::Dictation {
                    out.push(LinuxHotkeyEvent::DictationCombined {
                        symbol: 0,
                        states: 0,
                        press_id: held.press_id,
                        at: now,
                    });
                }
            }
        }
    }

    fn commit_release(
        &mut self,
        source: EventSource,
        keycode: u8,
        at: Instant,
        out: &mut Vec<LinuxHotkeyEvent>,
    ) {
        match source {
            EventSource::CoreGrab => {
                if let Some(held) = self.grab_held.remove(&keycode) {
                    if let Some(ev) = held.spec.action.release(
                        held.press_id,
                        held.spec.symbol,
                        held.spec.states,
                        at,
                    ) {
                        out.push(ev);
                    }
                }
            }
            EventSource::Xi2Raw => {
                self.held_modifiers.remove(&keycode);
                if let Some(held) = self.bare_held.remove(&keycode) {
                    if held.combined && held.spec.action == X11Action::Translation {
                        return;
                    }
                    if held.spec.action.fires_on_bare_release_only() {
                        if !held.combined {
                            out.push(held.spec.action.press(
                                held.press_id,
                                held.spec.symbol,
                                0,
                                at,
                            ));
                        }
                    } else if let Some(ev) =
                        held.spec
                            .action
                            .release(held.press_id, held.spec.symbol, 0, at)
                    {
                        out.push(ev);
                    }
                }
            }
        }
    }
}

struct WakeFd(OwnedFd);

impl WakeFd {
    fn new() -> Option<Self> {
        // SAFETY: eventfd creates a new kernel file descriptor owned by `OwnedFd`.
        let fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        (fd >= 0).then(|| {
            // SAFETY: `fd` was just created and verified non-negative.
            Self(unsafe { OwnedFd::from_raw_fd(fd) })
        })
    }

    fn wake(&self) {
        let value = 1u64.to_ne_bytes();
        // SAFETY: writing 8 bytes to a valid non-blocking eventfd never blocks.
        unsafe {
            let _ = libc::write(self.0.as_raw_fd(), value.as_ptr().cast(), value.len());
        }
    }

    fn drain(&self) {
        let mut buf = [0u8; 8];
        // SAFETY: reading 8 bytes from a valid non-blocking eventfd resets the counter.
        unsafe {
            let _ = libc::read(self.0.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len());
        }
    }

    fn as_raw_fd(&self) -> RawFd {
        self.0.as_raw_fd()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RegistrationStatus {
    pub(crate) last_error: Option<HotkeyInstallError>,
    pub(crate) dictation_registered: bool,
    pub(crate) registered_count: usize,
    xi2_raw_enabled: bool,
    detectable_auto_repeat: bool,
    pub(crate) disconnected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RegistrationOutcome {
    active: bool,
    partial: bool,
    last_error: Option<HotkeyInstallError>,
}

fn summarize_registration_outcome(
    registered_count: usize,
    conflicts: &[String],
    xi2_unavailable_bares: &[String],
    grab_errs: &[String],
    missing: &[String],
    unsupported: &[String],
) -> RegistrationOutcome {
    let mut primary_code: Option<&'static str> = None;
    let mut parts = Vec::new();
    let mut push = |code: &'static str, msg: String| {
        primary_code.get_or_insert(code);
        parts.push(msg);
    };
    if !conflicts.is_empty() {
        push(
            "x11_grab_conflict",
            format!(
                "X11 shortcut already grabbed by another application: {}",
                conflicts.join(", ")
            ),
        );
    }
    if !xi2_unavailable_bares.is_empty() {
        push(
            "x11_xi2_unavailable",
            format!(
                "XInput2 RawKey is unavailable for bare-modifier shortcuts: {}",
                xi2_unavailable_bares.join(", ")
            ),
        );
    }
    if !grab_errs.is_empty() {
        push(
            "x11_grab_failed",
            format!("X11 shortcut grab failed: {}", grab_errs.join(", ")),
        );
    }
    if !missing.is_empty() {
        push(
            "x11_keymap_missing",
            format!(
                "X11 keymap has no keycode for shortcut: {}",
                missing.join(", ")
            ),
        );
    }
    if !unsupported.is_empty() {
        push(
            "x11_unsupported_shortcut",
            format!("Unsupported X11 shortcut: {}", unsupported.join(", ")),
        );
    }
    let last_error = primary_code.map(|code| HotkeyInstallError {
        code: code.into(),
        message: parts.join("; "),
    });
    let active = registered_count > 0;
    let partial = active && last_error.is_some();
    RegistrationOutcome {
        active,
        partial,
        last_error,
    }
}

struct SharedState {
    text_access: Arc<crate::TextAccess>,
    queue: Mutex<VecDeque<LinuxHotkeyEvent>>,
    waker: Mutex<Option<std::thread::Thread>>,
    desired: Mutex<HotkeyRuntimeTarget>,
    enter_finish_active: AtomicBool,
    status: Mutex<RegistrationStatus>,
    stop: AtomicBool,
}

impl SharedState {
    fn wake_consumer(&self) {
        if let Some(thread) = self.waker.lock().unwrap().as_ref() {
            thread.unpark();
        }
    }

    fn push_events(&self, events: Vec<LinuxHotkeyEvent>) {
        if !events.is_empty() {
            for event in &events {
                if let LinuxHotkeyEvent::DictationReleased { press_id, .. } = event {
                    self.text_access.finish_x11_grab(*press_id);
                }
            }
            self.queue.lock().unwrap().extend(events);
            self.wake_consumer();
        }
    }

    fn update_status(&self, next: RegistrationStatus) {
        let changed = {
            let mut status = self.status.lock().unwrap();
            let changed = *status != next;
            *status = next;
            changed
        };
        if changed {
            self.wake_consumer();
        }
    }
}

pub struct X11HotkeyListener {
    shared: Arc<SharedState>,
    wake_fd: Arc<WakeFd>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl X11HotkeyListener {
    pub fn start_if_applicable(
        preferences: &UserPreferences,
        fcitx5_ready: bool,
        text_access: Arc<crate::TextAccess>,
    ) -> Option<Self> {
        let wayland = std::env::var("WAYLAND_DISPLAY").ok();
        let wayland_socket = std::env::var("WAYLAND_SOCKET").ok();
        let session = std::env::var("XDG_SESSION_TYPE").ok();
        let x11 = std::env::var("DISPLAY").ok();
        if !should_enable_x11_env(
            wayland.as_deref(),
            wayland_socket.as_deref(),
            session.as_deref(),
            x11.as_deref(),
            fcitx5_ready,
        ) {
            return None;
        }
        Self::start_on_display(None, preferences, text_access)
    }

    fn start_on_display(
        display: Option<String>,
        preferences: &UserPreferences,
        text_access: Arc<crate::TextAccess>,
    ) -> Option<Self> {
        let wake_fd = Arc::new(WakeFd::new()?);
        let shared = Arc::new(SharedState {
            text_access,
            queue: Mutex::new(VecDeque::new()),
            waker: Mutex::new(None),
            desired: Mutex::new(HotkeyRuntimeTarget::from_preferences(
                preferences,
                &crate::default_linux_platform_profile(),
            )),
            enter_finish_active: AtomicBool::new(false),
            status: Mutex::new(RegistrationStatus::default()),
            stop: AtomicBool::new(false),
        });
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<bool>(1);
        let worker_shared = Arc::clone(&shared);
        let worker_wake = Arc::clone(&wake_fd);
        let worker = std::thread::Builder::new()
            .name("openless-x11-hotkeys".into())
            .spawn(move || {
                let Some(mut x11) = X11Worker::connect(display.as_deref(), worker_shared) else {
                    let _ = ready_tx.send(false);
                    return;
                };
                if !x11.apply_initial_target() {
                    let _ = ready_tx.send(false);
                    return;
                }
                let _ = ready_tx.send(true);
                x11.run(worker_wake);
            })
            .ok()?;

        match ready_rx.recv_timeout(STARTUP_TIMEOUT) {
            Ok(true) => Some(Self {
                shared,
                wake_fd,
                worker: Some(worker),
            }),
            Ok(false) => {
                shared.stop.store(true, Ordering::Release);
                wake_fd.wake();
                let _ = worker.join();
                None
            }
            Err(_) => {
                shared.stop.store(true, Ordering::Release);
                wake_fd.wake();
                None
            }
        }
    }

    pub(crate) fn registration(&self) -> RegistrationStatus {
        self.shared.status.lock().unwrap().clone()
    }

    pub fn is_active(&self) -> bool {
        self.shared.status.lock().unwrap().registered_count != 0
    }

    pub fn last_error(&self) -> Option<HotkeyInstallError> {
        self.shared.status.lock().unwrap().last_error.clone()
    }

    pub fn status(&self) -> serde_json::Value {
        let status = self.registration();
        let active = status.registered_count != 0;
        serde_json::json!({
            "active": active,
            "partial": active && status.last_error.is_some(),
            "dictationRegistered": status.dictation_registered,
            "registeredCount": status.registered_count,
            "disconnected": status.disconnected,
            "xi2RawEnabled": status.xi2_raw_enabled,
            "detectableAutoRepeat": status.detectable_auto_repeat,
            "errorCode": status.last_error.as_ref().map(|e| e.code.as_str()),
            "error": status.last_error.as_ref().map(|e| e.message.as_str()),
        })
    }

    pub fn set_waker(&self, thread: std::thread::Thread) {
        *self.shared.waker.lock().unwrap() = Some(thread);
    }

    pub fn sync_preferences(&self, preferences: &UserPreferences) {
        let next = HotkeyRuntimeTarget::from_preferences(
            preferences,
            &crate::default_linux_platform_profile(),
        );
        let mut guard = self.shared.desired.lock().unwrap();
        if *guard != next {
            *guard = next;
            drop(guard);
            self.wake_fd.wake();
        }
    }

    pub fn set_enter_finish_active(&self, active: bool) {
        if self.shared.enter_finish_active.swap(active, Ordering::AcqRel) != active {
            self.wake_fd.wake();
        }
    }

    pub fn drain(&self) -> Vec<LinuxHotkeyEvent> {
        self.shared.queue.lock().unwrap().drain(..).collect()
    }
}

impl Drop for X11HotkeyListener {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        self.wake_fd.wake();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct SyncHint {
    observed_base_mods: Option<u16>,
    hierarchy_changed: bool,
}

struct X11Worker {
    conn: RustConnection,
    root: xproto::Window,
    keymap: KeyMap,
    xkb_enabled: bool,
    xi2_available: bool,
    raw_modifiers: bool,
    window_listener: Option<crate::text_access::WindowListener>,
    detectable_auto_repeat: bool,
    engine: HotkeyEngine,
    grabbed: Vec<(u8, ModMask)>,
    enter_finish_grabbed: Vec<(u8, ModMask)>,
    enter_finish_keycodes: Vec<u8>,
    enter_finish_applied: bool,
    enter_finish_grab_press_id: Option<u64>,
    current_target: Option<HotkeyRuntimeTarget>,
    apply_generation: u64,
    held_reconcile_at: Option<Instant>,
    shared: Arc<SharedState>,
}

impl X11Worker {
    fn connect(display: Option<&str>, shared: Arc<SharedState>) -> Option<Self> {
        let (conn, screen) = RustConnection::connect(display).ok()?;
        let root = conn.setup().roots.get(screen)?.root;
        let (xkb_enabled, detectable_auto_repeat) = init_xkb(&conn).ok()?;
        let xi2_available = probe_xi2(&conn).ok()?;
        if xi2_available {
            let hierarchy_mask = [xinput::EventMask {
                deviceid: u16::from(xinput::Device::ALL),
                mask: vec![xinput::XIEventMask::HIERARCHY],
            }];
            if let Ok(cookie) = conn.xinput_xi_select_events(root, &hierarchy_mask) {
                cookie.ignore_error();
            }
        }
        // GTK can report a transient FocusOut while we own an X11 grab.
        // Only permit focus recovery when we can also see the WM's own
        // active-window transitions, including non-AT-SPI applications.
        let window_listener = shared.text_access.watch_active_window(&conn, root);
        let keymap = KeyMap::load(&conn).ok()?;
        Some(Self {
            conn,
            root,
            keymap,
            xkb_enabled,
            xi2_available,
            raw_modifiers: false,
            window_listener,
            detectable_auto_repeat,
            engine: HotkeyEngine::default(),
            grabbed: Vec::new(),
            enter_finish_grabbed: Vec::new(),
            enter_finish_keycodes: Vec::new(),
            enter_finish_applied: false,
            enter_finish_grab_press_id: None,
            current_target: None,
            apply_generation: 0,
            held_reconcile_at: None,
            shared,
        })
    }

    fn apply_initial_target(&mut self) -> bool {
        let target = self.shared.desired.lock().unwrap().clone();
        let mut out = Vec::new();
        if self.apply_target(&target, &mut out).is_err() {
            return false;
        }
        self.current_target = Some(target);
        self.shared.push_events(out);
        true
    }

    fn run(mut self, wake_fd: Arc<WakeFd>) {
        let mut disconnected = false;
        let mut queued = None;
        while !self.shared.stop.load(Ordering::Acquire) {
            wake_fd.drain();
            if self.shared.stop.load(Ordering::Acquire) {
                break;
            }
            let mut out = Vec::new();
            let next_target = self.shared.desired.lock().unwrap().clone();
            if self.current_target.as_ref() != Some(&next_target) {
                if self.apply_target(&next_target, &mut out).is_err() {
                    disconnected = true;
                    self.shared.push_events(out);
                    break;
                }
                self.current_target = Some(next_target);
            }
            let mut sync = SyncHint::default();
            loop {
                let next = queued
                    .take()
                    .map_or_else(|| self.conn.poll_for_event(), |event| Ok(Some(event)));
                match next {
                    Ok(Some(event)) => {
                        if self.handle_event(event, &mut sync, &mut out).is_err() {
                            disconnected = true;
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(_) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            self.engine.flush_expired(Instant::now(), &mut out);
            if !disconnected && self.should_reconcile_keymap(sync, Instant::now()) {
                if self.reconcile_with_server(&mut out).is_err() {
                    disconnected = true;
                } else {
                    self.engine.flush_expired(Instant::now(), &mut out);
                }
            }
            self.finish_enter_grab_if_released();
            if !disconnected {
                let desired_enter = self.shared.enter_finish_active.load(Ordering::Acquire);
                if self.sync_enter_finish(desired_enter).is_err() {
                    disconnected = true;
                }
            }
            self.update_held_reconcile_deadline(Instant::now());
            self.shared.push_events(out);
            if disconnected || self.conn.flush().is_err() {
                disconnected = true;
                break;
            }
            // A synchronous grab/keymap reply can leave events buffered in
            // x11rb with no bytes left on the socket to wake poll().
            match self.conn.poll_for_event() {
                Ok(Some(event)) => queued = Some(event),
                Ok(None) => self.wait_ready(&wake_fd),
                Err(_) => {
                    disconnected = true;
                    break;
                }
            }
        }
        self.cleanup(disconnected);
    }

    fn wait_ready(&self, wake_fd: &WakeFd) {
        let timeout_ms = self
            .engine
            .next_deadline()
            .map_or(POLL_IDLE_TIMEOUT_MS, |d| {
                d.saturating_duration_since(Instant::now())
                    .as_millis()
                    .clamp(1, POLL_IDLE_TIMEOUT_MS as u128) as libc::c_int
            });
        let mut pfds = [
            libc::pollfd {
                fd: self.conn.stream().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: wake_fd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        // SAFETY: `pfds` points to 2 valid `pollfd` entries with open file descriptors.
        unsafe {
            let _ = libc::poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, timeout_ms);
        }
    }

    fn handle_event(
        &mut self,
        event: Event,
        sync: &mut SyncHint,
        out: &mut Vec<LinuxHotkeyEvent>,
    ) -> Result<(), ConnectionError> {
        let now = Instant::now();
        if self
            .window_listener
            .as_ref()
            .is_some_and(|watch| watch.dispatch(&event))
        {
            return Ok(());
        }
        match event {
            Event::KeyPress(ev) => {
                let mods = self.keymap.x11_state_to_canonical(u16::from(ev.state));
                let start = out.len();
                self.engine
                    .on_core_key_press(ev.detail, mods, ev.time, now, out);
                // Keep the grab through physical release. Early ungrab leaks
                // auto-repeat when a modifier is released before a printable
                // primary. Repeats must never grant another field a lease.
                if self.window_listener.is_some() {
                    match out[start..].last() {
                        Some(LinuxHotkeyEvent::DictationPressed { press_id, .. }) => {
                            self.shared.text_access.note_x11_grab(*press_id);
                        }
                        Some(LinuxHotkeyEvent::RecordingEnterFinish) => {
                            if let Some(held) = self.engine.grab_held.get(&ev.detail) {
                                if let Some(prev) = self.enter_finish_grab_press_id.replace(held.press_id) {
                                    self.shared.text_access.finish_x11_grab(prev);
                                }
                                self.shared.text_access.note_x11_grab(held.press_id);
                            }
                        }
                        _ => {}
                    }
                }
            }
            Event::KeyRelease(ev) => self.engine.on_core_key_release(ev.detail, ev.time, now),
            Event::XinputRawKeyPress(ev) => {
                if let Ok(kc) = u8::try_from(ev.detail) {
                    if kc != 0 {
                        let repeat = ev.flags.contains(xinput::KeyEventFlags::KEY_REPEAT);
                        self.engine.on_raw_key_press(kc, repeat, ev.time, now, out);
                    }
                }
            }
            Event::XinputRawKeyRelease(ev) => {
                if let Ok(kc) = u8::try_from(ev.detail) {
                    if kc != 0 {
                        self.engine.on_raw_key_release(kc, ev.time, now, out);
                    }
                }
            }
            Event::XkbStateNotify(ev) => {
                sync.observed_base_mods = Some(u16::from(ev.base_mods));
            }
            Event::XinputHierarchy(_) => {
                sync.hierarchy_changed = true;
            }
            Event::MappingNotify(ev)
                if ev.request == xproto::Mapping::KEYBOARD
                    || ev.request == xproto::Mapping::MODIFIER =>
            {
                self.keymap = KeyMap::load(&self.conn)?;
                if let Some(target) = self.current_target.clone() {
                    self.apply_target(&target, out)?;
                }
                *sync = SyncHint::default();
            }
            _ => {}
        }
        Ok(())
    }

    fn should_reconcile_keymap(&self, sync: SyncHint, now: Instant) -> bool {
        if sync.hierarchy_changed && (self.engine.has_unpending_held() || self.raw_modifiers) {
            return true;
        }
        if sync.observed_base_mods.is_some_and(|raw_base_mods| {
            self.engine.needs_keymap_sync_for_base_mods(
                &self.keymap,
                self.raw_modifiers,
                raw_base_mods,
            )
        }) {
            return true;
        }
        self.held_reconcile_at
            .is_some_and(|deadline| now >= deadline)
    }

    fn update_held_reconcile_deadline(&mut self, now: Instant) {
        let needs_watchdog = self.engine.has_unpending_held()
            || (!self.xkb_enabled && self.raw_modifiers && !self.engine.held_modifiers.is_empty());
        if !needs_watchdog {
            self.held_reconcile_at = None;
        } else if self.held_reconcile_at.is_none() {
            self.held_reconcile_at = Some(now + HELD_KEYMAP_WATCHDOG);
        }
    }

    fn reconcile_with_server(
        &mut self,
        out: &mut Vec<LinuxHotkeyEvent>,
    ) -> Result<(), ConnectionError> {
        self.held_reconcile_at = None;
        for _ in 0..2 {
            let start_gen = self.apply_generation;
            let cookie = self.conn.query_keymap()?;
            let query_seq = cookie.sequence_number();
            let reply = cookie.reply().map_err(reply_to_conn)?;

            let mut pre_sync = SyncHint::default();
            let mut deferred = Vec::new();
            while let Some((event, seq)) = self.conn.poll_for_event_with_sequence()? {
                if seq < query_seq {
                    self.handle_event(event, &mut pre_sync, out)?;
                } else {
                    deferred.push(event);
                }
            }

            if self.apply_generation == start_gen {
                self.engine.reconcile_physical_keymap(
                    &reply.keys,
                    self.raw_modifiers,
                    Instant::now(),
                    out,
                );
            }

            let mut post_sync = SyncHint::default();
            for event in deferred {
                self.handle_event(event, &mut post_sync, out)?;
            }
            if !self.should_reconcile_keymap(post_sync, Instant::now()) {
                break;
            }
        }
        Ok(())
    }

    fn sync_xi2(&mut self, needed: bool) -> Result<bool, ConnectionError> {
        if self.raw_modifiers == needed {
            return Ok(true);
        }
        if !self.xi2_available {
            return Ok(false);
        }
        // Standalone modifiers require both edges to detect companion keys.
        let keys = if needed {
            vec![xinput::XIEventMask::RAW_KEY_PRESS | xinput::XIEventMask::RAW_KEY_RELEASE]
        } else {
            Vec::new()
        };
        let mask = [xinput::EventMask {
            deviceid: u16::from(xinput::Device::ALL_MASTER),
            mask: keys,
        }];
        match self.conn.xinput_xi_select_events(self.root, &mask)?.check() {
            Ok(()) => {
                self.raw_modifiers = needed;
                Ok(true)
            }
            Err(ReplyError::ConnectionError(err)) => Err(err),
            Err(ReplyError::X11Error(_)) => Ok(false),
        }
    }

    fn enter_finish_key_held(&self) -> bool {
        self.enter_finish_keycodes
            .iter()
            .any(|kc| self.engine.grab_held.contains_key(kc))
    }

    fn finish_enter_grab_if_released(&mut self) {
        if !self.enter_finish_key_held() {
            if let Some(press_id) = self.enter_finish_grab_press_id.take() {
                self.shared.text_access.finish_x11_grab(press_id);
            }
        }
    }

    fn ungrab_enter_finish(&mut self, disconnected: bool) -> Result<(), ConnectionError> {
        if let Some(press_id) = self.enter_finish_grab_press_id.take() {
            self.shared.text_access.finish_x11_grab(press_id);
        }
        for kc in self.enter_finish_keycodes.drain(..) {
            if self
                .engine
                .grab_lookup
                .get(&(kc, 0))
                .is_some_and(|spec| spec.action == X11Action::RecordingEnterFinish)
            {
                self.engine.grab_lookup.remove(&(kc, 0));
            }
        }
        if !disconnected {
            for (kc, mask) in self.enter_finish_grabbed.drain(..) {
                self.conn.ungrab_key(kc, self.root, mask)?.ignore_error();
            }
        } else {
            self.enter_finish_grabbed.clear();
        }
        self.enter_finish_applied = false;
        Ok(())
    }

    fn sync_enter_finish(&mut self, desired: bool) -> Result<(), ConnectionError> {
        if desired == self.enter_finish_applied {
            return Ok(());
        }
        if !desired {
            // Keep the grab until the physical Return key is released so
            // auto-repeats never leak into the foreground app after finishing.
            if self.enter_finish_key_held() {
                return Ok(());
            }
            self.ungrab_enter_finish(false)?;
            self.conn.flush()?;
            return Ok(());
        }
        let keycodes: Vec<u8> = self
            .keymap
            .keycodes_for_keysym(XK_RETURN)
            .into_iter()
            .filter(|kc| !self.engine.grab_lookup.contains_key(&(*kc, 0)))
            .collect();
        if keycodes.is_empty() {
            self.enter_finish_applied = true;
            return Ok(());
        }
        let ignored = self.keymap.ignored_lock_masks();
        let mut cookies = Vec::new();
        for &kc in &keycodes {
            for &extra in &ignored {
                let cookie = self.conn.grab_key(
                    false,
                    self.root,
                    extra,
                    kc,
                    GrabMode::ASYNC,
                    GrabMode::ASYNC,
                )?;
                cookies.push((cookie, kc, extra));
            }
        }
        let mut ok_pairs = Vec::new();
        let mut failed = false;
        for (cookie, kc, mask) in cookies {
            match cookie.check() {
                Ok(()) => ok_pairs.push((kc, mask)),
                Err(ReplyError::ConnectionError(err)) => return Err(err),
                Err(ReplyError::X11Error(_)) => failed = true,
            }
        }
        if failed {
            for (kc, mask) in ok_pairs {
                self.conn.ungrab_key(kc, self.root, mask)?.ignore_error();
            }
            self.enter_finish_applied = true;
            return Ok(());
        }
        self.enter_finish_grabbed = ok_pairs;
        self.enter_finish_keycodes = keycodes.clone();
        for kc in keycodes {
            self.engine.grab_lookup.insert(
                (kc, 0),
                Spec {
                    symbol: XK_RETURN,
                    states: 0,
                    action: X11Action::RecordingEnterFinish,
                },
            );
        }
        self.enter_finish_applied = true;
        self.conn.flush()?;
        Ok(())
    }

    fn apply_target(
        &mut self,
        target: &HotkeyRuntimeTarget,
        out: &mut Vec<LinuxHotkeyEvent>,
    ) -> Result<(), ConnectionError> {
        self.apply_generation = self.apply_generation.wrapping_add(1);
        self.held_reconcile_at = None;
        self.engine.release_all_held(true, Instant::now(), out);
        self.ungrab_enter_finish(false)?;
        for (kc, mask) in self.grabbed.drain(..) {
            self.conn.ungrab_key(kc, self.root, mask)?.ignore_error();
        }
        self.engine.reset_bindings(&self.keymap.modifier_keycodes);

        let specs = collect_specs(target);
        let xi2_ok = self.sync_xi2(!specs.bares.is_empty())?;
        let (mut missing, mut conflicts, mut grab_errs) = (Vec::new(), Vec::new(), Vec::new());
        let mut registered_count = 0usize;

        if self.raw_modifiers {
            for (label, keysyms, spec) in &specs.bares {
                let mut codes = Vec::new();
                for &sym in *keysyms {
                    for kc in self.keymap.keycodes_for_keysym(sym) {
                        if !codes.contains(&kc) {
                            codes.push(kc);
                        }
                    }
                }
                if codes.is_empty() {
                    missing.push(label.clone());
                } else {
                    let mut inserted = false;
                    for kc in codes {
                        self.engine.bare_lookup.entry(kc).or_insert_with(|| {
                            inserted = true;
                            *spec
                        });
                    }
                    if inserted {
                        registered_count += 1;
                    }
                }
            }
            if self.engine.bare_lookup.is_empty() {
                self.sync_xi2(false)?;
            }
        }

        let ignored = self.keymap.ignored_lock_masks();
        let mut seen = HashSet::new();
        for (label, spec) in &specs.grabs {
            let keycodes = self.keymap.keycodes_for_keysym(spec.symbol);
            if keycodes.is_empty() {
                missing.push(label.clone());
                continue;
            }
            let base = self.keymap.canonical_to_x11_mods(spec.states);
            let mut cookies = Vec::new();
            for &kc in &keycodes {
                for &extra in &ignored {
                    let mask = base | extra;
                    if seen.contains(&(kc, u16::from(mask))) {
                        continue;
                    }
                    let cookie = self.conn.grab_key(
                        false,
                        self.root,
                        mask,
                        kc,
                        GrabMode::ASYNC,
                        GrabMode::ASYNC,
                    )?;
                    cookies.push((cookie, kc, mask));
                }
            }
            let (mut ok_pairs, mut bad_access, mut other) = (Vec::new(), false, None);
            for (cookie, kc, mask) in cookies {
                match cookie.check() {
                    Ok(()) => ok_pairs.push((kc, mask)),
                    Err(ReplyError::ConnectionError(err)) => return Err(err),
                    Err(ReplyError::X11Error(e)) if e.error_kind == ErrorKind::Access => {
                        bad_access = true
                    }
                    Err(ReplyError::X11Error(e)) => {
                        other.get_or_insert(e.error_kind);
                    }
                }
            }
            if bad_access || other.is_some() {
                for (kc, mask) in ok_pairs {
                    self.conn.ungrab_key(kc, self.root, mask)?.ignore_error();
                }
                if bad_access {
                    conflicts.push(label.clone());
                } else if let Some(kind) = other {
                    grab_errs.push(format!("{label} ({kind:?})"));
                }
                continue;
            }
            for (kc, mask) in ok_pairs {
                seen.insert((kc, u16::from(mask)));
                self.grabbed.push((kc, mask));
            }
            let mut inserted = false;
            for kc in keycodes {
                self.engine
                    .grab_lookup
                    .entry((kc, spec.states))
                    .or_insert_with(|| {
                        inserted = true;
                        *spec
                    });
            }
            if inserted {
                registered_count += 1;
            }
        }

        if self.raw_modifiers {
            let reply = self.conn.query_keymap()?.reply().map_err(reply_to_conn)?;
            self.engine.seed_held_modifiers(&reply.keys);
        }
        if self.shared.enter_finish_active.load(Ordering::Acquire) {
            self.sync_enter_finish(true)?;
        }
        self.conn.flush()?;

        let xi2_unavailable_bares: Vec<String> = if xi2_ok {
            Vec::new()
        } else {
            specs
                .bares
                .iter()
                .map(|(label, _, _)| label.clone())
                .collect()
        };
        let outcome = summarize_registration_outcome(
            registered_count,
            &conflicts,
            &xi2_unavailable_bares,
            &grab_errs,
            &missing,
            &specs.unsupported,
        );
        let dictation_registered = self
            .engine
            .bare_lookup
            .values()
            .chain(self.engine.grab_lookup.values())
            .any(|spec| spec.action == X11Action::Dictation);
        self.shared.update_status(RegistrationStatus {
            last_error: outcome.last_error,
            dictation_registered,
            registered_count,
            xi2_raw_enabled: self.raw_modifiers,
            detectable_auto_repeat: self.detectable_auto_repeat,
            disconnected: false,
        });
        Ok(())
    }

    fn cleanup(&mut self, disconnected: bool) {
        if let Some(listener) = self.window_listener.take() {
            if !disconnected {
                listener.handoff();
            }
        }
        let mut out = Vec::new();
        self.engine.release_all_held(true, Instant::now(), &mut out);
        self.shared.push_events(out);
        if !disconnected {
            let _ = self.ungrab_enter_finish(false);
            for (kc, mask) in self.grabbed.drain(..) {
                if let Ok(c) = self.conn.ungrab_key(kc, self.root, mask) {
                    c.ignore_error();
                }
            }
            let _ = self.sync_xi2(false);
            if self.xi2_available {
                let clear_all = [xinput::EventMask {
                    deviceid: u16::from(xinput::Device::ALL),
                    mask: Vec::new(),
                }];
                if let Ok(cookie) = self.conn.xinput_xi_select_events(self.root, &clear_all) {
                    cookie.ignore_error();
                }
            }
            let _ = self.conn.flush();
        } else {
            let _ = self.ungrab_enter_finish(true);
            self.grabbed.clear();
            self.raw_modifiers = false;
        }
        let last_error = disconnected.then(|| HotkeyInstallError {
            code: "x11_disconnected".into(),
            message: "X11 hotkey connection disconnected".into(),
        });
        self.shared.update_status(RegistrationStatus {
            last_error,
            dictation_registered: false,
            registered_count: 0,
            xi2_raw_enabled: false,
            detectable_auto_repeat: self.detectable_auto_repeat,
            disconnected,
        });
    }
}

fn reply_to_conn(err: ReplyError) -> ConnectionError {
    match err {
        ReplyError::ConnectionError(err) => err,
        ReplyError::X11Error(_) => ConnectionError::UnknownError,
    }
}

fn init_xkb(conn: &RustConnection) -> Result<(bool, bool), ConnectionError> {
    let cookie = match conn.xkb_use_extension(1, 0) {
        Ok(c) => c,
        Err(ConnectionError::UnsupportedExtension) => return Ok((false, false)),
        Err(err) => return Err(err),
    };
    match cookie.reply() {
        Ok(r) if r.supported => {}
        Ok(_) | Err(ReplyError::X11Error(_)) => return Ok((false, false)),
        Err(ReplyError::ConnectionError(err)) => return Err(err),
    }
    let detectable = match conn
        .xkb_per_client_flags(
            u16::from(xkb::ID::USE_CORE_KBD),
            xkb::PerClientFlag::DETECTABLE_AUTO_REPEAT,
            xkb::PerClientFlag::DETECTABLE_AUTO_REPEAT,
            xkb::BoolCtrl::default(),
            xkb::BoolCtrl::default(),
            xkb::BoolCtrl::default(),
        )?
        .reply()
    {
        Ok(r) => r.value.contains(xkb::PerClientFlag::DETECTABLE_AUTO_REPEAT),
        Err(ReplyError::X11Error(_)) => false,
        Err(ReplyError::ConnectionError(err)) => return Err(err),
    };
    let details = xkb::SelectEventsAux::new().state_notify(xkb::SelectEventsAuxStateNotify {
        affect_state: xkb::StatePart::MODIFIER_BASE,
        state_details: xkb::StatePart::MODIFIER_BASE,
    });
    let state_notify = match conn
        .xkb_select_events(
            u16::from(xkb::ID::USE_CORE_KBD),
            xkb::EventType::default(),
            xkb::EventType::default(),
            xkb::MapPart::default(),
            xkb::MapPart::default(),
            &details,
        )?
        .check()
    {
        Ok(()) => true,
        Err(ReplyError::X11Error(_)) => false,
        Err(ReplyError::ConnectionError(err)) => return Err(err),
    };
    Ok((state_notify, detectable))
}

fn probe_xi2(conn: &RustConnection) -> Result<bool, ConnectionError> {
    let cookie = match conn.xinput_xi_query_version(2, 2) {
        Ok(c) => c,
        Err(ConnectionError::UnsupportedExtension) => return Ok(false),
        Err(err) => return Err(err),
    };
    match cookie.reply() {
        Ok(r) => Ok(r.major_version >= 2),
        Err(ReplyError::X11Error(_)) => Ok(false),
        Err(ReplyError::ConnectionError(err)) => Err(err),
    }
}
