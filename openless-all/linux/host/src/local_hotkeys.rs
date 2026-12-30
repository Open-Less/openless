use std::collections::HashMap;
use std::time::{Duration, Instant};

use openless_core::shared_types::ShortcutBinding;
use openless_core::HotkeyRuntimeTarget;
use serde::{Deserialize, Serialize};

use crate::hotkeys::LinuxHotkeyEvent;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LocalHotkey {
    Dictation,
    Qa,
    QuickNote,
    Translation,
    SwitchStyle,
    SkipAutoStyle,
    SelectionPolish,
    OpenApp,
    LessComputer,
    LessComputerPanel,
    LessComputerQuick,
    StylePack(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LocalHotkeyEdgeKind {
    Pressed,
    Released,
    Combined,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalHotkeyEdge {
    pub hotkey: LocalHotkey,
    pub kind: LocalHotkeyEdgeKind,
    pub press_id: u64,
}

pub const LOCAL_PRESS_ID_BASE: u64 = 1 << 40;

static NEXT_LOCAL_PRESS_ID: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(LOCAL_PRESS_ID_BASE);

pub fn next_local_press_id() -> u64 {
    NEXT_LOCAL_PRESS_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub const HOTKEY_DEDUPE_WINDOW: Duration = Duration::from_millis(300);

pub fn match_hotkey(
    target: &HotkeyRuntimeTarget,
    pressed: &ShortcutBinding,
) -> Option<LocalHotkey> {
    let pressed_raw = crate::settings::shortcut_to_raw(pressed)
        .ok()
        .filter(|raw| raw.0 != 0);
    if pressed_raw.is_none() && bare_modifier_category(&pressed.primary).is_none() {
        return None;
    }
    let mut candidates: Vec<(Option<&ShortcutBinding>, LocalHotkey)> = vec![
        (Some(&target.dictation), LocalHotkey::Dictation),
        (target.qa.as_ref(), LocalHotkey::Qa),
        (target.quick_note.as_ref(), LocalHotkey::QuickNote),
        (
            target.selection_polish.as_ref(),
            LocalHotkey::SelectionPolish,
        ),
        (Some(&target.translation), LocalHotkey::Translation),
        (target.switch_style.as_ref(), LocalHotkey::SwitchStyle),
        (Some(&target.skip_auto_style), LocalHotkey::SkipAutoStyle),
        (target.open_app.as_ref(), LocalHotkey::OpenApp),
    ];
    if target.coding_agent_enabled {
        candidates.push((target.coding_agent_voice.as_ref(), LocalHotkey::LessComputer));
        candidates.push((target.coding_agent_panel.as_ref(), LocalHotkey::LessComputerPanel));
        candidates.push((target.coding_agent_quick.as_ref(), LocalHotkey::LessComputerQuick));
    }
    for (binding, hotkey) in candidates {
        let Some(binding) = binding else { continue };
        if binding_matches(binding, pressed, pressed_raw) {
            return Some(hotkey);
        }
    }
    for pack in &target.style_packs {
        if binding_matches(&pack.binding, pressed, pressed_raw) {
            return Some(LocalHotkey::StylePack(pack.pack_id.clone()));
        }
    }
    None
}

pub fn style_pack_raw(target: &HotkeyRuntimeTarget, pack_id: &str) -> Option<(u32, u32)> {
    target
        .style_packs
        .iter()
        .find(|pack| pack.pack_id == pack_id)
        .and_then(|pack| crate::settings::shortcut_to_raw(&pack.binding).ok())
        .filter(|raw| raw.0 != 0)
}

fn binding_matches(
    binding: &ShortcutBinding,
    pressed: &ShortcutBinding,
    pressed_raw: Option<(u32, u32)>,
) -> bool {
    if let Some(pressed_raw) = pressed_raw {
        if crate::settings::shortcut_to_raw(binding).ok() == Some(pressed_raw) {
            return true;
        }
    }
    if !binding.modifiers.is_empty() || !pressed.modifiers.is_empty() {
        return false;
    }
    match (
        bare_modifier_category(&binding.primary),
        bare_modifier_category(&pressed.primary),
    ) {
        (Some(left), Some(right)) => left == right,
        _ => false,
    }
}

fn bare_modifier_category(primary: &str) -> Option<&'static str> {
    Some(match primary.trim().to_ascii_lowercase().as_str() {
        "alt" | "option" | "opt" | "leftalt" | "rightalt" | "altleft" | "altright"
        | "leftoption" | "rightoption" => "alt",
        "control" | "ctrl" | "leftcontrol" | "rightcontrol" | "ctrlleft" | "ctrlright" => "ctrl",
        "shift" | "leftshift" | "rightshift" | "shiftleft" | "shiftright" => "shift",
        "super" | "meta" | "win" | "cmd" | "command" | "leftsuper" | "rightsuper" | "leftmeta"
        | "rightmeta" | "leftcmd" | "rightcmd" => "super",
        _ => return None,
    })
}

pub fn plugin_event_hotkey(
    event: &LinuxHotkeyEvent,
    target: &HotkeyRuntimeTarget,
) -> Option<LocalHotkey> {
    Some(match event {
        LinuxHotkeyEvent::DictationPressed { .. }
        | LinuxHotkeyEvent::DictationReleased { .. }
        | LinuxHotkeyEvent::DictationCombined { .. } => LocalHotkey::Dictation,
        LinuxHotkeyEvent::QaPressed => LocalHotkey::Qa,
        LinuxHotkeyEvent::QuickNotePressed => LocalHotkey::QuickNote,
        LinuxHotkeyEvent::SelectionPolishPressed => LocalHotkey::SelectionPolish,
        LinuxHotkeyEvent::TranslationPressed { symbol, states, .. } => {
            if !shortcut_event_matches(&target.translation, *symbol, *states) {
                return None;
            }
            LocalHotkey::Translation
        }
        LinuxHotkeyEvent::SwitchStylePressed => LocalHotkey::SwitchStyle,
        LinuxHotkeyEvent::SkipAutoStylePressed => LocalHotkey::SkipAutoStyle,
        LinuxHotkeyEvent::OpenAppPressed => LocalHotkey::OpenApp,
        LinuxHotkeyEvent::LessComputerPressed { .. }
        | LinuxHotkeyEvent::LessComputerReleased { .. }
        | LinuxHotkeyEvent::LessComputerCombined { .. } => LocalHotkey::LessComputer,
        LinuxHotkeyEvent::LessComputerPanelPressed => LocalHotkey::LessComputerPanel,
        LinuxHotkeyEvent::LessComputerQuickPressed => LocalHotkey::LessComputerQuick,
        LinuxHotkeyEvent::StylePackPressed { symbol, states } => {
            let raw = (*symbol, *states);
            target
                .style_packs
                .iter()
                .find(|pack| crate::settings::shortcut_to_raw(&pack.binding).ok() == Some(raw))
                .map(|pack| LocalHotkey::StylePack(pack.pack_id.clone()))?
        }
    })
}

fn shortcut_event_matches(binding: &ShortcutBinding, symbol: u32, states: u32) -> bool {
    let Ok((expected_symbol, expected_states)) = crate::settings::shortcut_to_raw(binding) else {
        return false;
    };
    const MODIFIERS: u32 = 0x01 | 0x04 | 0x08 | 0x40;
    let fold = |key: u32| {
        if (u32::from(b'a')..=u32::from(b'z')).contains(&key) {
            key - 32
        } else {
            key
        }
    };
    let actual = fold(symbol);
    let expected = fold(expected_symbol);
    if actual == expected {
        return states & MODIFIERS == expected_states & MODIFIERS;
    }
    if (0xffe1..=0xffee).contains(&actual) || (0xffe1..=0xffee).contains(&expected) {
        return false;
    }
    let shifted_pair = [
        (b';', b':'),
        (b',', b'<'),
        (b'.', b'>'),
        (b'/', b'?'),
        (b'\\', b'|'),
        (b'[', b'{'),
        (b']', b'}'),
        (b'\'', b'"'),
        (b'`', b'~'),
        (b'-', b'_'),
        (b'=', b'+'),
        (b'1', b'!'),
        (b'2', b'@'),
        (b'3', b'#'),
        (b'4', b'$'),
        (b'5', b'%'),
        (b'6', b'^'),
        (b'7', b'&'),
        (b'8', b'*'),
        (b'9', b'('),
        (b'0', b')'),
    ]
    .iter()
    .any(|(base, shifted)| {
        (actual == u32::from(*base) && expected == u32::from(*shifted))
            || (actual == u32::from(*shifted) && expected == u32::from(*base))
    });
    shifted_pair
        && expected_states & 0x01 != 0
        && states & (MODIFIERS & !0x01) == expected_states & (MODIFIERS & !0x01)
}

pub fn translation_hotkey_event(target: &HotkeyRuntimeTarget) -> Option<LinuxHotkeyEvent> {
    let (symbol, states) = crate::settings::shortcut_to_raw(&target.translation).ok()?;
    Some(LinuxHotkeyEvent::TranslationPressed { symbol, states, pressed: true })
}

#[derive(Default)]
pub struct HotkeyDeduplicator {
    seen: HashMap<LocalHotkey, SourceStamps>,
}

#[derive(Default)]
struct SourceStamps {
    local: Option<Instant>,
    signal: Option<Instant>,
}

impl HotkeyDeduplicator {
    pub fn accept_local(&mut self, hotkey: &LocalHotkey, at: Instant) -> bool {
        let stamps = self.seen.entry(hotkey.clone()).or_default();
        let accepted = stamps
            .signal
            .is_none_or(|signal| at.saturating_duration_since(signal) >= HOTKEY_DEDUPE_WINDOW);
        if accepted {
            stamps.local = Some(at);
        }
        accepted
    }

    pub fn accept_signal(&mut self, hotkey: &LocalHotkey, at: Instant) -> bool {
        let stamps = self.seen.entry(hotkey.clone()).or_default();
        let accepted = stamps
            .local
            .is_none_or(|local| at.saturating_duration_since(local) >= HOTKEY_DEDUPE_WINDOW);
        if accepted {
            stamps.signal = Some(at);
        }
        accepted
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openless_core::shared_types::{HotkeyMode, StylePackHotkey};

    fn binding(primary: &str, modifiers: &[&str]) -> ShortcutBinding {
        ShortcutBinding {
            primary: primary.to_string(),
            modifiers: modifiers.iter().map(|tag| tag.to_string()).collect(),
        }
    }

    fn target() -> HotkeyRuntimeTarget {
        HotkeyRuntimeTarget {
            dictation: binding("A", &["alt"]),
            dictation_mode: HotkeyMode::Toggle,
            qa: Some(binding(";", &["ctrl", "shift"])),
            qa_companion_key: "Space".into(),
            quick_note: None,
            translation: binding("Z", &["alt"]),
            switch_style: Some(binding("S", &["ctrl", "shift"])),
            skip_auto_style: binding("Space", &["alt"]),
            open_app: None,
            selection_polish: Some(binding("X", &["alt"])),
            coding_agent_enabled: true,
            coding_agent_voice: Some(binding("V", &["alt"])),
            coding_agent_panel: None,
            coding_agent_quick: None,
            style_packs: vec![StylePackHotkey {
                pack_id: "pack-1".to_string(),
                binding: binding("1", &["ctrl", "alt"]),
            }],
        }
    }

    #[test]
    fn a_configured_combo_matches_its_own_keysym_pair() {
        let target = target();
        assert_eq!(
            match_hotkey(&target, &binding("A", &["alt"])),
            Some(LocalHotkey::Dictation)
        );
        assert_eq!(
            match_hotkey(&target, &binding(";", &["ctrl", "shift"])),
            Some(LocalHotkey::Qa)
        );
        assert_eq!(match_hotkey(&target, &binding("B", &["alt"])), None);
        assert_eq!(
            match_hotkey(&target, &binding("Z", &["alt"])),
            Some(LocalHotkey::Translation)
        );
        assert_eq!(match_hotkey(&target, &binding("A", &["ctrl"])), None);
    }

    #[test]
    fn implied_shift_matches_regardless_of_the_recorded_shift_tag() {
        let mut target = target();
        target.qa = Some(binding(":", &["ctrl"]));
        assert_eq!(
            match_hotkey(&target, &binding(":", &["ctrl"])),
            Some(LocalHotkey::Qa)
        );
        assert_eq!(
            match_hotkey(&target, &binding(":", &["ctrl", "shift"])),
            Some(LocalHotkey::Qa)
        );
    }

    #[test]
    fn a_bare_modifier_binding_matches_the_modifier_itself() {
        let mut target = target();
        target.dictation = binding("AltRight", &[]);
        assert_eq!(
            match_hotkey(&target, &binding("AltRight", &[])),
            Some(LocalHotkey::Dictation)
        );
        assert_eq!(
            match_hotkey(&target, &binding("LeftAlt", &[])),
            Some(LocalHotkey::Dictation)
        );
        assert_eq!(match_hotkey(&target, &binding("Shift", &[])), None);
        assert_eq!(match_hotkey(&target, &binding("A", &["alt"])), None);
    }

    #[test]
    fn style_pack_bindings_match_by_pack_id() {
        let target = target();
        assert_eq!(
            match_hotkey(&target, &binding("1", &["ctrl", "alt"])),
            Some(LocalHotkey::StylePack("pack-1".to_string()))
        );
    }

    #[test]
    fn plugin_events_map_to_the_same_hotkey_identity() {
        let target = target();
        let event = |event| plugin_event_hotkey(&event, &target);
        assert_eq!(
            event(LinuxHotkeyEvent::DictationPressed {
                symbol: 0x61,
                states: 8,
                press_id: 1,
                at: Instant::now(),
            }),
            Some(LocalHotkey::Dictation)
        );
        assert_eq!(event(LinuxHotkeyEvent::QaPressed), Some(LocalHotkey::Qa));
        let (symbol, states) = crate::settings::shortcut_to_raw(&binding("1", &["ctrl", "alt"]))
            .expect("style pack hotkey converts");
        assert_eq!(
            event(LinuxHotkeyEvent::StylePackPressed { symbol, states }),
            Some(LocalHotkey::StylePack("pack-1".to_string()))
        );
        assert_eq!(
            event(LinuxHotkeyEvent::StylePackPressed {
                symbol: 0xffff,
                states: 0
            }),
            None
        );
    }

    #[test]
    fn the_dedupe_window_swallows_the_other_source_in_both_directions() {
        let hotkey = LocalHotkey::Dictation;
        let start = Instant::now();
        let mut dedupe = HotkeyDeduplicator::default();

        assert!(dedupe.accept_local(&hotkey, start));
        assert!(!dedupe.accept_signal(&hotkey, start + Duration::from_millis(50)));
        assert!(dedupe.accept_signal(
            &hotkey,
            start + HOTKEY_DEDUPE_WINDOW + Duration::from_millis(1)
        ));

        let later = start + Duration::from_secs(5);
        let mut dedupe = HotkeyDeduplicator::default();
        assert!(dedupe.accept_signal(&hotkey, later));
        assert!(!dedupe.accept_local(&hotkey, later + Duration::from_millis(10)));
        assert!(dedupe.accept_local(&hotkey, later + HOTKEY_DEDUPE_WINDOW));
    }

    #[test]
    fn local_press_ids_never_collide_with_plugin_signal_ids() {
        let first = next_local_press_id();
        let second = next_local_press_id();
        assert!(first >= LOCAL_PRESS_ID_BASE);
        assert!(second > first);
    }
}
