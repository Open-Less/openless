use super::*;
use openless_core::shared_types::{ShortcutBinding, StylePackHotkey};

fn binding(primary: &str, modifiers: &[&str]) -> ShortcutBinding {
    ShortcutBinding {
        primary: primary.to_string(),
        modifiers: modifiers.iter().map(|m| m.to_string()).collect(),
    }
}

fn minimal_combo_prefs(dictation: ShortcutBinding) -> UserPreferences {
    let mut prefs = UserPreferences::default_for_profile(&crate::default_linux_platform_profile());
    prefs.dictation_hotkey = dictation;
    prefs.qa_hotkey = None;
    prefs.quick_note_hotkey = None;
    prefs.selection_polish_hotkey = None;
    prefs.translation_hotkey = ShortcutBinding::unassigned();
    prefs.skip_auto_style_hotkey = ShortcutBinding::unassigned();
    prefs.switch_style_hotkey = None;
    prefs.open_app_hotkey = None;
    prefs.style_pack_hotkeys.clear();
    prefs
}

#[test]
fn x11_fallback_enables_only_for_explicit_non_wayland_x11_without_fcitx5() {
    assert!(should_enable_x11_fallback(None, Some(":0"), false));
    assert!(should_enable_x11_fallback(Some("  "), Some(":1"), false));
    assert!(!should_enable_x11_fallback(
        Some("wayland-0"),
        Some(":0"),
        false
    ));
    assert!(!should_enable_x11_fallback(None, Some(":0"), true));
    assert!(!should_enable_x11_fallback(None, None, false));

    assert!(should_enable_x11_env(
        None,
        None,
        Some("x11"),
        Some(":0"),
        false
    ));
    assert!(should_enable_x11_env(
        None,
        None,
        Some("X11"),
        Some(":0"),
        false
    ));
    assert!(should_enable_x11_env(None, None, None, Some(":99"), false));
    // Never connect to XWayland when Wayland is signaled by any standard variable.
    assert!(!should_enable_x11_env(
        Some("wayland-0"),
        None,
        Some("x11"),
        Some(":0"),
        false,
    ));
    assert!(!should_enable_x11_env(
        None,
        Some("12"),
        Some("x11"),
        Some(":0"),
        false,
    ));
    assert!(!should_enable_x11_env(
        None,
        None,
        Some("wayland"),
        Some(":0"),
        false,
    ));
    assert!(!should_enable_x11_env(
        None,
        None,
        Some("tty"),
        Some(":0"),
        false,
    ));
}

#[test]
fn collect_specs_separates_default_bare_modifiers_from_combo_grabs() {
    let mut prefs = UserPreferences::default_for_profile(&crate::default_linux_platform_profile());
    prefs.style_pack_hotkeys.push(StylePackHotkey {
        pack_id: "code".into(),
        binding: binding("1", &["ctrl", "alt"]),
    });
    let target =
        HotkeyRuntimeTarget::from_preferences(&prefs, &crate::default_linux_platform_profile());
    let specs = collect_specs(&target);
    assert!(specs.unsupported.is_empty());

    assert!(specs
        .bares
        .iter()
        .any(|(_, syms, spec)| spec.action == X11Action::Dictation
            && spec.symbol == XK_ALT_R
            && *syms == [XK_ALT_R]));
    assert!(specs
        .bares
        .iter()
        .any(|(_, syms, spec)| spec.action == X11Action::Translation
            && spec.symbol == XK_SHIFT_L
            && *syms == [XK_SHIFT_L, XK_SHIFT_R]));
    assert!(specs
        .bares
        .iter()
        .any(|(_, syms, spec)| spec.action == X11Action::SkipAuto
            && spec.symbol == XK_ALT_L
            && *syms == [XK_ALT_L]));

    assert!(!specs.grabs.iter().any(|(_, spec)| {
        spec.action == X11Action::Qa
            || (spec.symbol == u32::from(b';') && spec.states == (MOD_SHIFT | MOD_CTRL))
    }));
    assert!(specs
        .grabs
        .iter()
        .any(|(_, spec)| spec.action == X11Action::SwitchStyle
            && spec.symbol == u32::from(b's')
            && spec.states == (MOD_SHIFT | MOD_CTRL)));
    assert!(specs
        .grabs
        .iter()
        .any(|(_, spec)| spec.action == X11Action::OpenApp
            && spec.symbol == u32::from(b'o')
            && spec.states == (MOD_SHIFT | MOD_CTRL)));
    assert!(specs
        .grabs
        .iter()
        .any(|(_, spec)| spec.action == X11Action::StylePack(u32::from(b'1'), MOD_CTRL | MOD_ALT)));

    let mut unsupported_prefs = minimal_combo_prefs(binding("MediaPlayPause", &[]));
    unsupported_prefs.quick_note_hotkey = Some(binding("Space", &["ctrl", "alt"]));
    let unsupported_target = HotkeyRuntimeTarget::from_preferences(
        &unsupported_prefs,
        &crate::default_linux_platform_profile(),
    );
    let unsupported_specs = collect_specs(&unsupported_target);
    assert_eq!(unsupported_specs.unsupported.len(), 1);
    assert_eq!(unsupported_specs.grabs.len(), 1);
}

#[test]
fn keymap_prefers_column_zero_over_fake_xkb_modifier_keycodes_and_detects_mod_masks() {
    // Keycodes 60..=70 with 2 keysyms per keycode:
    // 60: Shift_L, 61: Control_L, 62: Alt_L, 63: Alt_R, 64: Super_L,
    // 65: space, 66: Num_Lock, 67: fake XKB <ALT> [0, Alt_L], 68: Caps_Lock
    let min_kc = 60u8;
    let keysyms: Vec<u32> = vec![
        XK_SHIFT_L,
        0, // 60
        XK_CONTROL_L,
        0, // 61
        XK_ALT_L,
        0xffe7, // 62
        XK_ALT_R,
        0xffe8, // 63
        XK_SUPER_L,
        0, // 64
        0x20,
        0, // 65
        XK_NUM_LOCK,
        0, // 66
        0,
        XK_ALT_L, // 67 (fake XKB virtual key)
        0xffe5,
        0, // 68 (Caps_Lock)
    ];
    // 8 modifier rows, 2 keycodes per modifier:
    // Shift(0)=60, Lock(1)=68, Control(2)=61, Mod1(3)=62,63, Mod2(4)=0, Mod3(5)=66(NumLock), Mod4(6)=64, Mod5(7)=0
    let modmap = vec![
        60, 0, // Shift
        68, 0, // Lock
        61, 0, // Control
        62, 63, // Mod1 (Alt)
        0, 0, // Mod2
        66, 0, // Mod3 (NumLock)
        64, 0, // Mod4 (Super)
        0, 0, // Mod5
    ];
    let keymap = KeyMap::from_x11_tables(min_kc, 2, &keysyms, &modmap);
    assert_eq!(keymap.keycodes_for_keysym(XK_ALT_L), vec![62]);
    assert_eq!(keymap.keycodes_for_keysym(XK_ALT_R), vec![63]);
    assert_eq!(keymap.keycodes_for_keysym(0x20), vec![65]);
    assert_eq!(keymap.alt_mask, u16::from(ModMask::M1));
    assert_eq!(keymap.super_mask, u16::from(ModMask::M4));
    assert_eq!(keymap.num_lock_mask, u16::from(ModMask::M3));
    assert!(keymap.modifier_keycodes.contains(&60));
    assert!(keymap.modifier_keycodes.contains(&63));
    assert!(!keymap.modifier_keycodes.contains(&68)); // CapsLock excluded
    assert!(!keymap.modifier_keycodes.contains(&66)); // NumLock excluded

    let ignored = keymap.ignored_lock_masks();
    assert_eq!(ignored.len(), 4);
    assert!(ignored.contains(&(ModMask::LOCK | ModMask::M3)));

    // AltGr fallback when XK_ALT_R is absent from layout, including Mod5 mapping when
    // xkeyboard-config only lists virtual <LVL3> in Mod5's modifier map.
    let altgr_syms = vec![XK_ISO_LEVEL3_SHIFT, 0];
    let altgr_map = KeyMap::from_x11_tables(108, 2, &altgr_syms, &[]);
    assert_eq!(altgr_map.keycodes_for_keysym(XK_ALT_R), vec![108]);
    assert_eq!(altgr_map.level3_mask, u16::from(ModMask::M5));
    assert_eq!(
        altgr_map.modifier_bits_for_keycode(108),
        u16::from(ModMask::M5)
    );
    assert_ne!(altgr_map.tracked_x11_mod_mask() & u16::from(ModMask::M5), 0);
    assert_eq!(altgr_map.x11_state_to_canonical(u16::from(ModMask::M5)), 0);

    // Keycodes 92..=108: 92 is virtual <LVL3> [0, ISO_Level3_Shift] in Mod5, 108 is physical <RALT>.
    let mut xkb_syms = vec![0u32; (108 - 92 + 1) * 2];
    xkb_syms[1] = XK_ISO_LEVEL3_SHIFT; // 92 col 1
    xkb_syms[(108 - 92) * 2] = XK_ISO_LEVEL3_SHIFT; // 108 col 0
    let xkb_modmap = vec![0, 0, 0, 0, 0, 0, 0, 92];
    let xkb_altgr = KeyMap::from_x11_tables(92, 2, &xkb_syms, &xkb_modmap);
    assert_eq!(xkb_altgr.keycodes_for_keysym(XK_ALT_R), vec![108]);
    assert_eq!(xkb_altgr.level3_mask, u16::from(ModMask::M5));
    assert_eq!(
        xkb_altgr.modifier_bits_for_keycode(108),
        u16::from(ModMask::M5)
    );
}

#[test]
fn registration_outcome_keeps_partial_active_and_deactivates_only_when_empty() {
    let ok = summarize_registration_outcome(3, &[], &[], &[], &[], &[]);
    assert!(ok.active);
    assert!(!ok.partial);
    assert!(ok.last_error.is_none());

    let partial = summarize_registration_outcome(
        2,
        &["open_app (Ctrl+Shift+O)".into()],
        &[],
        &[],
        &[],
        &["dictation (MediaPlayPause)".into()],
    );
    assert!(partial.active);
    assert!(partial.partial);
    let err = partial.last_error.expect("partial conflict error");
    assert_eq!(err.code, "x11_grab_conflict");
    assert!(err.message.contains("open_app"));
    assert!(err.message.contains("MediaPlayPause"));

    let total_conflict = summarize_registration_outcome(
        0,
        &["dictation (Ctrl+Alt+Space)".into()],
        &[],
        &[],
        &[],
        &[],
    );
    assert!(!total_conflict.active);
    assert!(!total_conflict.partial);
    assert_eq!(
        total_conflict.last_error.as_ref().map(|e| e.code.as_str()),
        Some("x11_grab_conflict")
    );

    let xi2_partial =
        summarize_registration_outcome(1, &[], &["dictation (Right Alt)".into()], &[], &[], &[]);
    assert!(xi2_partial.active);
    assert!(xi2_partial.partial);
    assert_eq!(
        xi2_partial.last_error.as_ref().map(|e| e.code.as_str()),
        Some("x11_xi2_unavailable")
    );

    let empty = summarize_registration_outcome(0, &[], &[], &[], &[], &[]);
    assert!(!empty.active);
    assert!(!empty.partial);
    assert!(empty.last_error.is_none());
}

#[test]
fn engine_pairs_grab_press_release_and_defeats_split_packet_repeat() {
    let mut engine = HotkeyEngine::default();
    engine.grab_lookup.insert(
        (65, MOD_CTRL | MOD_ALT),
        Spec {
            symbol: 0x20,
            states: MOD_CTRL | MOD_ALT,
            action: X11Action::Dictation,
        },
    );
    let t0 = Instant::now();
    let mut out = Vec::new();

    // Press Ctrl+Alt+Space.
    engine.on_core_key_press(65, MOD_CTRL | MOD_ALT, 1000, t0, &mut out);
    assert_eq!(out.len(), 1);
    let LinuxHotkeyEvent::DictationPressed { press_id, .. } = out.pop().unwrap() else {
        panic!("expected DictationPressed");
    };

    // DetectableAutoRepeat duplicate KeyPress while held is ignored.
    engine.on_core_key_press(
        65,
        MOD_CTRL | MOD_ALT,
        1040,
        t0 + Duration::from_millis(40),
        &mut out,
    );
    assert!(out.is_empty());

    // Split-packet auto-repeat: KeyRelease arrives in read #1, KeyPress with same X11 timestamp
    // arrives 3ms later in read #2. Must NOT emit Released or a second Pressed.
    let t1 = t0 + Duration::from_millis(100);
    engine.on_core_key_release(65, 1100, t1);
    assert!(out.is_empty());
    engine.flush_expired(t1 + Duration::from_millis(3), &mut out);
    assert!(out.is_empty());
    engine.on_core_key_press(
        65,
        MOD_CTRL | MOD_ALT,
        1100,
        t1 + Duration::from_millis(3),
        &mut out,
    );
    engine.flush_expired(t1 + Duration::from_millis(20), &mut out);
    assert!(out.is_empty());

    // Genuine release (even if modifiers were already released) commits once deadline expires.
    let t2 = t0 + Duration::from_millis(200);
    engine.on_core_key_release(65, 1200, t2);
    assert!(out.is_empty());
    engine.flush_expired(t2 + REPEAT_COALESCE_WINDOW, &mut out);
    assert_eq!(out.len(), 1);
    assert!(matches!(
        out.pop().unwrap(),
        LinuxHotkeyEvent::DictationReleased { press_id: id, .. } if id == press_id
    ));

    // Genuine rapid re-tap with a distinct timestamp flushes previous release before new press.
    let t3 = t0 + Duration::from_millis(300);
    engine.on_core_key_press(65, MOD_CTRL | MOD_ALT, 1300, t3, &mut out);
    let LinuxHotkeyEvent::DictationPressed { press_id: id2, .. } = out.pop().unwrap() else {
        panic!("expected second DictationPressed");
    };
    engine.on_core_key_release(65, 1320, t3 + Duration::from_millis(20));
    engine.on_core_key_press(
        65,
        MOD_CTRL | MOD_ALT,
        1323,
        t3 + Duration::from_millis(23),
        &mut out,
    );
    assert_eq!(out.len(), 2);
    assert!(matches!(
        out[0],
        LinuxHotkeyEvent::DictationReleased { press_id, .. } if press_id == id2
    ));
    assert!(matches!(
        out[1],
        LinuxHotkeyEvent::DictationPressed { press_id, .. } if press_id != id2
    ));
}

#[test]
fn engine_bare_modifiers_support_right_option_cancel_combos_and_never_store_typing() {
    let mut engine = HotkeyEngine::default();
    let mods: HashSet<u8> = [37, 50, 62, 64, 108].into_iter().collect();
    engine.reset_bindings(&mods);
    engine.bare_lookup.insert(
        108,
        Spec {
            symbol: XK_ALT_R,
            states: 0,
            action: X11Action::Dictation,
        },
    );
    engine.bare_lookup.insert(
        64,
        Spec {
            symbol: XK_ALT_L,
            states: 0,
            action: X11Action::SkipAuto,
        },
    );
    engine.bare_lookup.insert(
        50,
        Spec {
            symbol: XK_SHIFT_L,
            states: 0,
            action: X11Action::Translation,
        },
    );

    let t0 = Instant::now();
    let mut out = Vec::new();

    // 1. Ordinary typing produces zero events and leaves zero typing state behind.
    for (idx, kc) in [43u8, 26, 46, 46, 32].into_iter().enumerate() {
        let ts = 100 + idx as u32 * 10;
        let now = t0 + Duration::from_millis(u64::from(ts));
        engine.on_raw_key_press(kc, false, ts, now, &mut out);
        engine.on_raw_key_release(kc, ts + 5, now + Duration::from_millis(5), &mut out);
    }
    assert!(out.is_empty());
    assert!(engine.held_modifiers.is_empty());
    assert!(engine.pending.is_empty());

    // 2. Clean RightOption tap + split-packet raw repeat defense.
    let t1 = t0 + Duration::from_millis(200);
    engine.on_raw_key_press(108, false, 200, t1, &mut out);
    let LinuxHotkeyEvent::DictationPressed {
        press_id: tap_id,
        symbol,
        states,
        ..
    } = out.pop().unwrap()
    else {
        panic!("expected bare RightOption DictationPressed");
    };
    assert_eq!((symbol, states), (XK_ALT_R, 0));
    engine.on_raw_key_press(108, true, 230, t1 + Duration::from_millis(30), &mut out);
    engine.on_raw_key_release(108, 250, t1 + Duration::from_millis(50), &mut out);
    engine.on_raw_key_press(108, false, 250, t1 + Duration::from_millis(53), &mut out);
    engine.flush_expired(t1 + Duration::from_millis(70), &mut out);
    assert!(
        out.is_empty(),
        "split-packet raw repeat must not emit release"
    );

    // Release RightOption, then type 'a' 2ms later: release flushes BEFORE 'a', no false Combined.
    engine.on_raw_key_release(108, 280, t1 + Duration::from_millis(80), &mut out);
    engine.on_raw_key_press(38, false, 282, t1 + Duration::from_millis(82), &mut out);
    assert_eq!(out.len(), 1);
    assert!(matches!(
        out.pop().unwrap(),
        LinuxHotkeyEvent::DictationReleased { press_id, .. } if press_id == tap_id
    ));
    engine.on_raw_key_release(38, 290, t1 + Duration::from_millis(90), &mut out);

    // 3. RightOption + 'c' combo emits DictationCombined with scrubbed (0, 0) payload.
    let t2 = t0 + Duration::from_millis(400);
    engine.on_raw_key_press(108, false, 400, t2, &mut out);
    let LinuxHotkeyEvent::DictationPressed {
        press_id: combo_id, ..
    } = out.pop().unwrap()
    else {
        panic!("expected DictationPressed");
    };
    engine.on_raw_key_press(54, false, 410, t2 + Duration::from_millis(10), &mut out);
    assert!(matches!(
        out.pop().unwrap(),
        LinuxHotkeyEvent::DictationCombined { symbol: 0, states: 0, press_id, .. }
            if press_id == combo_id
    ));
    engine.on_raw_key_release(54, 420, t2 + Duration::from_millis(20), &mut out);
    engine.on_raw_key_release(108, 430, t2 + Duration::from_millis(30), &mut out);
    engine.flush_expired(t2 + Duration::from_millis(40), &mut out);
    assert!(matches!(
        out.pop().unwrap(),
        LinuxHotkeyEvent::DictationReleased { press_id, .. } if press_id == combo_id
    ));

    // 4. Holding Ctrl_L before Alt_R or Shift_L suppresses bare activation.
    let t3 = t0 + Duration::from_millis(500);
    engine.on_raw_key_press(37, false, 500, t3, &mut out);
    engine.on_raw_key_press(108, false, 510, t3 + Duration::from_millis(10), &mut out);
    engine.on_raw_key_press(50, false, 515, t3 + Duration::from_millis(15), &mut out);
    engine.on_raw_key_release(50, 520, t3 + Duration::from_millis(20), &mut out);
    engine.on_raw_key_release(108, 525, t3 + Duration::from_millis(25), &mut out);
    engine.on_raw_key_release(37, 530, t3 + Duration::from_millis(30), &mut out);
    engine.flush_expired(t3 + Duration::from_millis(50), &mut out);
    assert!(out.is_empty());

    // 5. Bare LeftAlt (SkipAutoStyle): clean tap fires on release; LeftAlt+Tab does not fire.
    let t4 = t0 + Duration::from_millis(600);
    engine.on_raw_key_press(64, false, 600, t4, &mut out);
    assert!(out.is_empty());
    engine.on_raw_key_release(64, 620, t4 + Duration::from_millis(20), &mut out);
    engine.flush_expired(t4 + Duration::from_millis(30), &mut out);
    assert_eq!(out, vec![LinuxHotkeyEvent::SkipAutoStylePressed]);
    out.clear();

    engine.on_raw_key_press(64, false, 650, t4 + Duration::from_millis(50), &mut out);
    engine.on_raw_key_press(23, false, 660, t4 + Duration::from_millis(60), &mut out);
    engine.on_raw_key_release(23, 670, t4 + Duration::from_millis(70), &mut out);
    engine.on_raw_key_release(64, 680, t4 + Duration::from_millis(80), &mut out);
    engine.flush_expired(t4 + Duration::from_millis(95), &mut out);
    assert!(out.is_empty());

    // Typing Shift+letter must invalidate a prospective translation tap.
    engine.on_raw_key_press(50, false, 701, t4 + Duration::from_millis(101), &mut out);
    assert!(matches!(
        out.pop(),
        Some(LinuxHotkeyEvent::TranslationPressed { pressed: true, .. })
    ));
    engine.on_raw_key_press(38, false, 703, t4 + Duration::from_millis(103), &mut out);
    engine.on_raw_key_release(38, 704, t4 + Duration::from_millis(104), &mut out);
    engine.on_raw_key_release(50, 706, t4 + Duration::from_millis(106), &mut out);
    engine.flush_expired(t4 + Duration::from_millis(130), &mut out);
    assert!(matches!(
        out.as_slice(),
        [LinuxHotkeyEvent::TranslationPressed {
            symbol: 0,
            pressed: false,
            ..
        }]
    ));
    out.clear();

    // 6. Holding bare RightOption + tapping bare Shift enables translation without cancelling
    // dictation, while pressing a third key cancels dictation.
    let t5 = t0 + Duration::from_millis(800);
    engine.on_raw_key_press(108, false, 800, t5, &mut out);
    let LinuxHotkeyEvent::DictationPressed {
        press_id: hold_id, ..
    } = out.pop().unwrap()
    else {
        panic!("expected DictationPressed");
    };
    engine.on_raw_key_press(50, false, 820, t5 + Duration::from_millis(20), &mut out);
    assert_eq!(
        out.pop(),
        Some(LinuxHotkeyEvent::TranslationPressed {
            at: t5 + Duration::from_millis(20),
            symbol: XK_SHIFT_L,
            states: 0,
            pressed: true,
        })
    );
    engine.on_raw_key_release(50, 840, t5 + Duration::from_millis(40), &mut out);
    engine.flush_expired(t5 + Duration::from_millis(50), &mut out);
    assert_eq!(
        out.pop(),
        Some(LinuxHotkeyEvent::TranslationPressed {
            at: t5 + Duration::from_millis(40),
            symbol: XK_SHIFT_L,
            states: 0,
            pressed: false,
        })
    );
    engine.on_raw_key_release(108, 860, t5 + Duration::from_millis(60), &mut out);
    engine.flush_expired(t5 + Duration::from_millis(75), &mut out);
    assert!(matches!(
        out.pop().unwrap(),
        LinuxHotkeyEvent::DictationReleased { press_id, .. } if press_id == hold_id
    ));
}

#[test]
fn engine_disconnect_and_reconfigure_synthesize_cancel_and_release_once() {
    let mut engine = HotkeyEngine::default();
    let mods: HashSet<u8> = [50, 108].into_iter().collect();
    engine.reset_bindings(&mods);
    engine.bare_lookup.insert(
        108,
        Spec {
            symbol: XK_ALT_R,
            states: 0,
            action: X11Action::Dictation,
        },
    );
    engine.bare_lookup.insert(
        50,
        Spec {
            symbol: XK_SHIFT_L,
            states: 0,
            action: X11Action::Translation,
        },
    );

    let t0 = Instant::now();
    let mut out = Vec::new();
    engine.on_raw_key_press(108, false, 100, t0, &mut out);
    let LinuxHotkeyEvent::DictationPressed { press_id, .. } = out.pop().unwrap() else {
        panic!("expected DictationPressed");
    };
    engine.on_raw_key_press(50, false, 110, t0 + Duration::from_millis(10), &mut out);
    out.clear();

    engine.release_all_held(true, t0 + Duration::from_millis(20), &mut out);
    let combined = out
        .iter()
        .position(|ev| matches!(ev, LinuxHotkeyEvent::DictationCombined { press_id: id, .. } if *id == press_id))
        .expect("synthetic DictationCombined");
    let released = out
        .iter()
        .position(|ev| matches!(ev, LinuxHotkeyEvent::DictationReleased { press_id: id, .. } if *id == press_id))
        .expect("synthetic DictationReleased");
    assert!(combined < released);
    assert!(out.iter().any(|ev| matches!(
        ev,
        LinuxHotkeyEvent::TranslationPressed { pressed: false, .. }
    )));

    out.clear();
    engine.release_all_held(true, t0 + Duration::from_millis(30), &mut out);
    engine.on_raw_key_release(108, 140, t0 + Duration::from_millis(40), &mut out);
    engine.flush_expired(t0 + Duration::from_millis(60), &mut out);
    assert!(out.is_empty());
}

fn keymap_bits_with(down: &[u8]) -> [u8; 32] {
    let mut bits = [0u8; 32];
    for &kc in down {
        bits[usize::from(kc / 8)] |= 1u8 << (kc % 8);
    }
    bits
}

#[test]
fn engine_core_grab_press_flushes_pending_raw_release_without_false_combined() {
    let mut engine = HotkeyEngine::default();
    let mods: HashSet<u8> = [37, 50, 64, 108].into_iter().collect();
    engine.reset_bindings(&mods);
    engine.bare_lookup.insert(
        108,
        Spec {
            symbol: XK_ALT_R,
            states: 0,
            action: X11Action::Dictation,
        },
    );
    engine.bare_lookup.insert(
        64,
        Spec {
            symbol: XK_ALT_L,
            states: 0,
            action: X11Action::SkipAuto,
        },
    );
    engine.grab_lookup.insert(
        (39, MOD_CTRL | MOD_SHIFT),
        Spec {
            symbol: u32::from(b's'),
            states: MOD_CTRL | MOD_SHIFT,
            action: X11Action::SwitchStyle,
        },
    );
    engine.grab_lookup.insert(
        (65, MOD_CTRL | MOD_ALT),
        Spec {
            symbol: 0x20,
            states: MOD_CTRL | MOD_ALT,
            action: X11Action::Dictation,
        },
    );

    let t0 = Instant::now();
    let mut out = Vec::new();

    // 1. Bare RightAlt released, then CoreGrab pressed 3ms later (<8ms):
    // must flush pending XI2 Raw release first and NEVER emit DictationCombined.
    engine.on_raw_key_press(108, false, 100, t0, &mut out);
    let LinuxHotkeyEvent::DictationPressed {
        press_id: tap_id, ..
    } = out.pop().unwrap()
    else {
        panic!("expected DictationPressed");
    };
    engine.on_raw_key_release(108, 150, t0 + Duration::from_millis(50), &mut out);
    assert!(out.is_empty());
    engine.on_core_key_press(
        39,
        MOD_CTRL | MOD_SHIFT,
        153,
        t0 + Duration::from_millis(53),
        &mut out,
    );
    assert_eq!(out.len(), 2);
    assert!(matches!(
        out[0],
        LinuxHotkeyEvent::DictationReleased { press_id, .. } if press_id == tap_id
    ));
    assert_eq!(out[1], LinuxHotkeyEvent::SwitchStylePressed);
    out.clear();
    engine.on_core_key_release(39, 170, t0 + Duration::from_millis(70));
    engine.flush_expired(t0 + Duration::from_millis(90), &mut out);
    assert!(out.is_empty());

    // 2. Bare LeftAlt (fires on release only) released, then CoreGrab pressed 3ms later:
    // SkipAutoStylePressed must still fire rather than being falsely cancelled.
    let t1 = t0 + Duration::from_millis(200);
    engine.on_raw_key_press(64, false, 200, t1, &mut out);
    engine.on_raw_key_release(64, 220, t1 + Duration::from_millis(20), &mut out);
    engine.on_core_key_press(
        39,
        MOD_CTRL | MOD_SHIFT,
        223,
        t1 + Duration::from_millis(23),
        &mut out,
    );
    assert_eq!(
        out,
        vec![
            LinuxHotkeyEvent::SkipAutoStylePressed,
            LinuxHotkeyEvent::SwitchStylePressed,
        ]
    );
    out.clear();
    engine.on_core_key_release(39, 240, t1 + Duration::from_millis(40));
    engine.flush_expired(t1 + Duration::from_millis(60), &mut out);
    assert!(out.is_empty());

    // 3. Contrast: when bare RightAlt is STILL held (no pending release), CoreGrab MUST emit Combined.
    let t2 = t0 + Duration::from_millis(400);
    engine.on_raw_key_press(108, false, 400, t2, &mut out);
    let LinuxHotkeyEvent::DictationPressed {
        press_id: held_id, ..
    } = out.pop().unwrap()
    else {
        panic!("expected DictationPressed");
    };
    engine.on_core_key_press(
        39,
        MOD_CTRL | MOD_SHIFT,
        410,
        t2 + Duration::from_millis(10),
        &mut out,
    );
    assert_eq!(out.len(), 2);
    assert!(matches!(
        out[0],
        LinuxHotkeyEvent::DictationCombined { symbol: 0, states: 0, press_id, .. }
            if press_id == held_id
    ));
    assert_eq!(out[1], LinuxHotkeyEvent::SwitchStylePressed);
    out.clear();
    engine.on_core_key_release(39, 420, t2 + Duration::from_millis(20));
    engine.on_raw_key_release(108, 430, t2 + Duration::from_millis(30), &mut out);
    engine.flush_expired(t2 + Duration::from_millis(50), &mut out);
    assert!(matches!(
        out.pop().unwrap(),
        LinuxHotkeyEvent::DictationReleased { press_id, .. } if press_id == held_id
    ));

    // 4. DetectableAutoRepeat duplicate CoreGrab press while held must not prematurely cancel
    // or flush an unrelated bare modifier press/release.
    let t3 = t0 + Duration::from_millis(600);
    engine.on_core_key_press(65, MOD_CTRL | MOD_ALT, 600, t3, &mut out);
    let LinuxHotkeyEvent::DictationPressed {
        press_id: grab_id, ..
    } = out.pop().unwrap()
    else {
        panic!("expected CoreGrab DictationPressed");
    };
    engine.on_raw_key_press(64, false, 610, t3 + Duration::from_millis(10), &mut out);
    engine.on_core_key_press(
        65,
        MOD_CTRL | MOD_ALT,
        640,
        t3 + Duration::from_millis(40),
        &mut out,
    );
    assert!(out.is_empty());
    engine.on_raw_key_release(64, 650, t3 + Duration::from_millis(50), &mut out);
    engine.flush_expired(t3 + Duration::from_millis(65), &mut out);
    assert_eq!(out, vec![LinuxHotkeyEvent::SkipAutoStylePressed]);
    out.clear();
    engine.on_core_key_release(65, 670, t3 + Duration::from_millis(70));
    engine.flush_expired(t3 + Duration::from_millis(85), &mut out);
    assert!(matches!(
        out.pop().unwrap(),
        LinuxHotkeyEvent::DictationReleased { press_id, .. } if press_id == grab_id
    ));
}

#[test]
fn engine_reconciles_lost_keyup_and_vt_switch_respecting_mod5_and_multikey() {
    // Keycodes 37..=108: 37=Ctrl_L, 50=Shift_L, 64=Alt_L, 65=Space,
    // 92=virtual <LVL3> [0, ISO_Level3_Shift] in Mod5, 108=physical AltGr [ISO_Level3_Shift, 0].
    let min_kc = 37u8;
    let mut keysyms = vec![0u32; usize::from(108 - min_kc + 1) * 2];
    let mut set_sym = |kc: u8, col: usize, sym: u32| {
        keysyms[usize::from(kc - min_kc) * 2 + col] = sym;
    };
    set_sym(37, 0, XK_CONTROL_L);
    set_sym(50, 0, XK_SHIFT_L);
    set_sym(64, 0, XK_ALT_L);
    set_sym(65, 0, 0x20);
    set_sym(92, 1, XK_ISO_LEVEL3_SHIFT);
    set_sym(108, 0, XK_ISO_LEVEL3_SHIFT);
    let modmap = vec![
        50, // Shift
        0,  // Lock
        37, // Control
        64, // Mod1 (Alt)
        0,  // Mod2
        0,  // Mod3
        0,  // Mod4
        92, // Mod5 (ISO_Level3_Shift)
    ];
    let keymap = KeyMap::from_x11_tables(min_kc, 2, &keysyms, &modmap);
    let m5 = u16::from(ModMask::M5);
    let shift = u16::from(ModMask::SHIFT);

    let mut engine = HotkeyEngine::default();
    engine.reset_bindings(&keymap.modifier_keycodes);
    engine.bare_lookup.insert(
        108,
        Spec {
            symbol: XK_ALT_R,
            states: 0,
            action: X11Action::Dictation,
        },
    );
    engine.bare_lookup.insert(
        50,
        Spec {
            symbol: XK_SHIFT_L,
            states: 0,
            action: X11Action::Translation,
        },
    );
    engine.bare_lookup.insert(
        64,
        Spec {
            symbol: XK_ALT_L,
            states: 0,
            action: X11Action::SkipAuto,
        },
    );
    engine.grab_lookup.insert(
        (65, MOD_CTRL | MOD_ALT),
        Spec {
            symbol: 0x20,
            states: MOD_CTRL | MOD_ALT,
            action: X11Action::Dictation,
        },
    );

    let t0 = Instant::now();
    let mut out = Vec::new();

    // 1. Holding AltGr (Mod5) alone and with Shift_L matches XkbStateNotify without triggering sync.
    engine.on_raw_key_press(108, false, 100, t0, &mut out);
    let LinuxHotkeyEvent::DictationPressed {
        press_id: altgr_id, ..
    } = out.pop().unwrap()
    else {
        panic!("expected DictationPressed");
    };
    assert!(!engine.needs_keymap_sync_for_base_mods(&keymap, true, m5));

    engine.on_raw_key_press(50, false, 110, t0 + Duration::from_millis(10), &mut out);
    assert!(matches!(
        out.pop(),
        Some(LinuxHotkeyEvent::TranslationPressed { pressed: true, .. })
    ));
    assert!(!engine.needs_keymap_sync_for_base_mods(&keymap, true, m5 | shift));

    // Releasing Shift_L places it in pending; XkbStateNotify(Mod5) must NOT request sync or cancel it.
    engine.on_raw_key_release(50, 120, t0 + Duration::from_millis(20), &mut out);
    assert!(!engine.needs_keymap_sync_for_base_mods(&keymap, true, m5));
    // Even if physical keymap reconciliation runs during the 8ms window, pending 50 is preserved
    // and live 108 stays held.
    engine.reconcile_physical_keymap(
        &keymap_bits_with(&[108]),
        true,
        t0 + Duration::from_millis(22),
        &mut out,
    );
    assert!(out.is_empty());
    engine.flush_expired(t0 + Duration::from_millis(30), &mut out);
    assert!(matches!(
        out.pop(),
        Some(LinuxHotkeyEvent::TranslationPressed { pressed: false, .. })
    ));

    // 2. Lost keyup on Ctrl_L while AltGr (Mod5) is still physically down:
    // only stale Ctrl_L is cleared, AltGr stays held without false release.
    engine.on_raw_key_press(37, false, 140, t0 + Duration::from_millis(40), &mut out);
    assert!(matches!(
        out.pop(),
        Some(LinuxHotkeyEvent::DictationCombined { press_id, .. }) if press_id == altgr_id
    ));
    assert!(engine.needs_keymap_sync_for_base_mods(&keymap, true, m5));
    engine.reconcile_physical_keymap(
        &keymap_bits_with(&[108]),
        true,
        t0 + Duration::from_millis(45),
        &mut out,
    );
    assert!(out.is_empty());
    assert!(!engine.held_modifiers.contains(&37));
    assert!(engine.held_modifiers.contains(&108));
    assert!(engine.bare_held.contains_key(&108));

    // 3. VT switch drops AltGr (108) keyup: XkbStateNotify(0) triggers reconcile, which emits
    // DictationReleased (no duplicate Combined since already combined) and unblocks fresh presses.
    assert!(engine.needs_keymap_sync_for_base_mods(&keymap, true, 0));
    engine.reconcile_physical_keymap(
        &keymap_bits_with(&[]),
        true,
        t0 + Duration::from_millis(60),
        &mut out,
    );
    assert_eq!(out.len(), 1);
    assert!(matches!(
        out.pop().unwrap(),
        LinuxHotkeyEvent::DictationReleased { press_id, .. } if press_id == altgr_id
    ));
    assert!(engine.bare_held.is_empty());
    assert!(engine.held_modifiers.is_empty());

    // Uncombined AltGr lost keyup emits Combined before Released so Core cancels cleanly.
    let t1 = t0 + Duration::from_millis(100);
    engine.on_raw_key_press(108, false, 200, t1, &mut out);
    let LinuxHotkeyEvent::DictationPressed {
        press_id: fresh_id, ..
    } = out.pop().unwrap()
    else {
        panic!("expected fresh DictationPressed after recovery");
    };
    engine.reconcile_physical_keymap(
        &keymap_bits_with(&[]),
        true,
        t1 + Duration::from_millis(20),
        &mut out,
    );
    assert_eq!(out.len(), 2);
    assert!(matches!(
        out[0],
        LinuxHotkeyEvent::DictationCombined { press_id, .. } if press_id == fresh_id
    ));
    assert!(matches!(
        out[1],
        LinuxHotkeyEvent::DictationReleased { press_id, .. } if press_id == fresh_id
    ));
    out.clear();

    // 4. CoreGrab Ctrl+Alt+Space: releasing modifiers while Space stays down must NOT emit release;
    // losing KeyRelease(Space) recovers cleanly so the next press is not swallowed.
    let t2 = t0 + Duration::from_millis(200);
    engine.on_core_key_press(65, MOD_CTRL | MOD_ALT, 300, t2, &mut out);
    let LinuxHotkeyEvent::DictationPressed {
        press_id: grab_id, ..
    } = out.pop().unwrap()
    else {
        panic!("expected CoreGrab DictationPressed");
    };
    assert!(engine.needs_keymap_sync_for_base_mods(&keymap, false, 0));
    engine.reconcile_physical_keymap(
        &keymap_bits_with(&[65]),
        false,
        t2 + Duration::from_millis(10),
        &mut out,
    );
    assert!(
        out.is_empty(),
        "physically held CoreGrab key must not be released"
    );
    assert!(engine.held_modifiers.is_empty());

    engine.reconcile_physical_keymap(
        &keymap_bits_with(&[]),
        false,
        t2 + Duration::from_millis(20),
        &mut out,
    );
    assert_eq!(out.len(), 2);
    assert!(matches!(
        out[0],
        LinuxHotkeyEvent::DictationCombined { press_id, .. } if press_id == grab_id
    ));
    assert!(matches!(
        out[1],
        LinuxHotkeyEvent::DictationReleased { press_id, .. } if press_id == grab_id
    ));
    out.clear();
    engine.on_core_key_press(
        65,
        MOD_CTRL | MOD_ALT,
        330,
        t2 + Duration::from_millis(30),
        &mut out,
    );
    assert!(matches!(
        out.pop(),
        Some(LinuxHotkeyEvent::DictationPressed { press_id, .. }) if press_id != grab_id
    ));
    engine.reconcile_physical_keymap(
        &keymap_bits_with(&[]),
        false,
        t2 + Duration::from_millis(40),
        &mut out,
    );
    out.clear();

    // 5. Returning from VT while Ctrl_L is already held seeds held_modifiers so bare LeftAlt
    // does not falsely fire SkipAutoStylePressed; lost LeftAlt keyup also never fires SkipAuto.
    let t3 = t0 + Duration::from_millis(300);
    engine.reconcile_physical_keymap(&keymap_bits_with(&[37]), true, t3, &mut out);
    assert!(engine.held_modifiers.contains(&37));
    engine.on_raw_key_press(64, false, 400, t3 + Duration::from_millis(5), &mut out);
    engine.on_raw_key_release(64, 410, t3 + Duration::from_millis(15), &mut out);
    engine.flush_expired(t3 + Duration::from_millis(30), &mut out);
    assert!(out.is_empty());

    engine.reconcile_physical_keymap(
        &keymap_bits_with(&[]),
        true,
        t3 + Duration::from_millis(40),
        &mut out,
    );
    engine.on_raw_key_press(64, false, 450, t3 + Duration::from_millis(50), &mut out);
    engine.reconcile_physical_keymap(
        &keymap_bits_with(&[]),
        true,
        t3 + Duration::from_millis(60),
        &mut out,
    );
    assert!(
        out.is_empty(),
        "lost LeftAlt keyup must not fire SkipAutoStylePressed"
    );
}

// ---- Isolated Xvfb integration tests (run on Linux under `xvfb-run`) ----

mod xvfb {
    use super::*;
    use std::io::IoSlice;
    use std::path::Path;
    use std::process::{Child, Command, Stdio};
    use x11rb::connection::RequestConnection;
    use x11rb::protocol::xproto::{
        CreateWindowAux, EventMask, InputFocus, WindowClass, KEY_PRESS_EVENT, KEY_RELEASE_EVENT,
    };

    struct XTest<'a> {
        conn: &'a RustConnection,
        opcode: u8,
        pressed: Vec<u8>,
    }

    impl<'a> XTest<'a> {
        fn new(conn: &'a RustConnection) -> Self {
            let ext = conn
                .query_extension(b"XTEST")
                .unwrap()
                .reply()
                .expect("Xvfb must expose XTEST");
            assert!(ext.present, "XTEST extension not present in Xvfb");
            Self {
                conn,
                opcode: ext.major_opcode,
                pressed: Vec::new(),
            }
        }

        fn send(&self, press: bool, keycode: u8) {
            let mut req = [0u8; 36];
            req[0] = self.opcode;
            req[1] = 2; // XTestFakeInput
            req[2..4].copy_from_slice(&9u16.to_ne_bytes());
            req[4] = if press {
                KEY_PRESS_EVENT
            } else {
                KEY_RELEASE_EVENT
            };
            req[5] = keycode;
            self.conn
                .send_request_without_reply(&[IoSlice::new(&req)], Vec::new())
                .unwrap()
                .check()
                .unwrap();
            self.conn.flush().unwrap();
        }

        fn press(&mut self, keycode: u8) {
            self.send(true, keycode);
            self.pressed.push(keycode);
        }

        fn release(&mut self, keycode: u8) {
            self.send(false, keycode);
            if let Some(pos) = self.pressed.iter().rposition(|&k| k == keycode) {
                self.pressed.remove(pos);
            }
        }
    }

    impl Drop for XTest<'_> {
        fn drop(&mut self) {
            while let Some(kc) = self.pressed.pop() {
                let mut req = [0u8; 36];
                req[0] = self.opcode;
                req[1] = 2;
                req[2..4].copy_from_slice(&9u16.to_ne_bytes());
                req[4] = KEY_RELEASE_EVENT;
                req[5] = kc;
                if let Ok(cookie) = self
                    .conn
                    .send_request_without_reply(&[IoSlice::new(&req)], Vec::new())
                {
                    cookie.ignore_error();
                }
            }
            let _ = self.conn.flush();
        }
    }

    struct PrivateXvfb {
        display: String,
        child: Child,
    }

    impl PrivateXvfb {
        fn spawn() -> Self {
            for num in 120u16..220 {
                let socket = format!("/tmp/.X11-unix/X{num}");
                let lock = format!("/tmp/.X{num}-lock");
                if Path::new(&socket).exists() || Path::new(&lock).exists() {
                    continue;
                }
                let display = format!(":{num}");
                let mut child = Command::new("Xvfb")
                    .args([&display, "-screen", "0", "640x480x24", "-nolisten", "tcp"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .expect("Xvfb binary must be installed to run Xvfb regression tests");
                let deadline = Instant::now() + Duration::from_secs(3);
                while Instant::now() < deadline {
                    if let Ok(Some(_)) = child.try_wait() {
                        break;
                    }
                    if RustConnection::connect(Some(&display)).is_ok() {
                        return Self { display, child };
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                let _ = child.kill();
                let _ = child.wait();
            }
            panic!("could not start a private Xvfb display");
        }

        fn kill_now(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    impl Drop for PrivateXvfb {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    fn current_xvfb_display() -> String {
        std::env::var("DISPLAY").expect("run Xvfb tests under xvfb-run")
    }

    fn wait_event(
        listener: &X11HotkeyListener,
        pending: &mut VecDeque<LinuxHotkeyEvent>,
    ) -> LinuxHotkeyEvent {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(ev) = pending.pop_front() {
                return ev;
            }
            pending.extend(listener.drain());
            if pending.is_empty() {
                assert!(
                    Instant::now() < deadline,
                    "timed out waiting for X11 hotkey event"
                );
                std::thread::park_timeout(Duration::from_millis(15));
            }
        }
    }

    fn wait_until(desc: &str, mut cond: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while !cond() {
            assert!(Instant::now() < deadline, "timed out waiting for: {desc}");
            std::thread::park_timeout(Duration::from_millis(15));
        }
    }

    #[test]
    #[ignore = "requires an isolated Xvfb display; run under xvfb-run"]
    fn xvfb_checked_grab_reports_bad_access_and_recovers_on_rebind() {
        let display = current_xvfb_display();
        let (rival, screen) = RustConnection::connect(Some(&display)).unwrap();
        let root = rival.setup().roots[screen].root;
        let keymap = KeyMap::load(&rival).unwrap();
        let space_kc = keymap.keycodes_for_keysym(0x20)[0];
        let mask = keymap.canonical_to_x11_mods(MOD_CTRL | MOD_ALT);
        rival
            .grab_key(
                false,
                root,
                mask,
                space_kc,
                GrabMode::ASYNC,
                GrabMode::ASYNC,
            )
            .unwrap()
            .check()
            .unwrap();

        let prefs = minimal_combo_prefs(binding("Space", &["ctrl", "alt"]));
        let listener =
            X11HotkeyListener::start_on_display(Some(display), &prefs, Default::default()).unwrap();
        listener.set_waker(std::thread::current());

        assert!(
            !listener.is_active(),
            "BadAccess must never report active/Installed"
        );
        let err = listener
            .last_error()
            .expect("BadAccess must expose a registration error");
        assert_eq!(err.code, "x11_grab_conflict");

        let updated = minimal_combo_prefs(binding("k", &["ctrl", "alt"]));
        listener.sync_preferences(&updated);
        wait_until("rebound shortcut becomes active", || {
            listener.is_active() && listener.last_error().is_none()
        });
    }

    #[test]
    #[ignore = "requires an isolated Xvfb display; run under xvfb-run"]
    fn xvfb_combo_grab_pairs_press_and_release_when_modifier_released_first() {
        let display = current_xvfb_display();
        let (helper, _) = RustConnection::connect(Some(&display)).unwrap();
        let keymap = KeyMap::load(&helper).unwrap();
        let ctrl_kc = keymap.keycodes_for_keysym(XK_CONTROL_L)[0];
        let alt_kc = keymap.keycodes_for_keysym(XK_ALT_L)[0];
        let space_kc = keymap.keycodes_for_keysym(0x20)[0];

        let prefs = minimal_combo_prefs(binding("Space", &["ctrl", "alt"]));
        let listener =
            X11HotkeyListener::start_on_display(Some(display), &prefs, Default::default()).unwrap();
        listener.set_waker(std::thread::current());
        assert!(listener.is_active());
        assert_eq!(listener.status()["xi2RawEnabled"], false);

        let mut xtest = XTest::new(&helper);
        let mut pending = VecDeque::new();
        xtest.press(ctrl_kc);
        xtest.press(alt_kc);
        xtest.press(space_kc);

        let LinuxHotkeyEvent::DictationPressed { press_id, .. } =
            wait_event(&listener, &mut pending)
        else {
            panic!("expected DictationPressed");
        };

        // Release modifiers before primary key; release must still pair with press_id.
        xtest.release(ctrl_kc);
        xtest.release(alt_kc);
        std::thread::sleep(Duration::from_millis(20));
        xtest.release(space_kc);

        assert!(matches!(
            wait_event(&listener, &mut pending),
            LinuxHotkeyEvent::DictationReleased { press_id: id, .. } if id == press_id
        ));
    }

    #[test]
    #[ignore = "requires an isolated Xvfb display; run under xvfb-run"]
    fn xvfb_default_bare_right_option_works_and_never_swallows_app_combos() {
        let display = current_xvfb_display();
        let (app, screen) = RustConnection::connect(Some(&display)).unwrap();
        let root = app.setup().roots[screen].root;
        let win = app.generate_id().unwrap();
        app.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            win,
            root,
            0,
            0,
            64,
            64,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new().event_mask(
                EventMask::KEY_PRESS | EventMask::KEY_RELEASE | EventMask::STRUCTURE_NOTIFY,
            ),
        )
        .unwrap()
        .check()
        .unwrap();
        app.map_window(win).unwrap().check().unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if matches!(app.poll_for_event().unwrap(), Some(Event::MapNotify(ev)) if ev.window == win)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        app.set_input_focus(InputFocus::POINTER_ROOT, win, x11rb::CURRENT_TIME)
            .unwrap()
            .check()
            .unwrap();

        let keymap = KeyMap::load(&app).unwrap();
        let alt_r = keymap.keycodes_for_keysym(XK_ALT_R)[0];
        let alt_l = keymap.keycodes_for_keysym(XK_ALT_L)[0];
        let key_a = keymap.keycodes_for_keysym(u32::from(b'a'))[0];

        let prefs = UserPreferences::default_for_profile(&crate::default_linux_platform_profile());
        let listener =
            X11HotkeyListener::start_on_display(Some(display), &prefs, Default::default()).unwrap();
        listener.set_waker(std::thread::current());
        assert!(listener.is_active(), "status={}", listener.status());
        assert!(listener.last_error().is_none());
        assert_eq!(listener.status()["xi2RawEnabled"], true);

        let mut xtest = XTest::new(&app);
        let mut pending = VecDeque::new();

        // 1. Clean bare RightOption tap.
        xtest.press(alt_r);
        let LinuxHotkeyEvent::DictationPressed {
            press_id: tap_id, ..
        } = wait_event(&listener, &mut pending)
        else {
            panic!("expected bare RightOption DictationPressed");
        };
        std::thread::sleep(Duration::from_millis(20));
        xtest.release(alt_r);
        assert!(matches!(
            wait_event(&listener, &mut pending),
            LinuxHotkeyEvent::DictationReleased { press_id, .. } if press_id == tap_id
        ));

        // Drain app window events before combo check.
        while app.poll_for_event().unwrap().is_some() {}

        // 2. RightOption + 'a' must reach the focused app window AND cancel dictation cleanly.
        xtest.press(alt_r);
        let LinuxHotkeyEvent::DictationPressed {
            press_id: combo_id, ..
        } = wait_event(&listener, &mut pending)
        else {
            panic!("expected DictationPressed");
        };
        std::thread::sleep(Duration::from_millis(15));
        xtest.press(key_a);
        assert!(matches!(
            wait_event(&listener, &mut pending),
            LinuxHotkeyEvent::DictationCombined { symbol: 0, states: 0, press_id, .. }
                if press_id == combo_id
        ));
        xtest.release(key_a);
        std::thread::sleep(Duration::from_millis(15));
        xtest.release(alt_r);
        assert!(matches!(
            wait_event(&listener, &mut pending),
            LinuxHotkeyEvent::DictationReleased { press_id, .. } if press_id == combo_id
        ));

        let mut app_saw_alt_a = false;
        let check_deadline = Instant::now() + Duration::from_secs(1);
        let alt_or_level3 = keymap.alt_mask | u16::from(ModMask::M5);
        while Instant::now() < check_deadline && !app_saw_alt_a {
            if let Some(Event::KeyPress(ev)) = app.poll_for_event().unwrap() {
                if ev.detail == key_a && (u16::from(ev.state) & alt_or_level3) != 0 {
                    app_saw_alt_a = true;
                }
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert!(
            app_saw_alt_a,
            "bare RightOption must not swallow Alt+a from focused apps"
        );

        // 3. Bare LeftAlt tap triggers SkipAutoStylePressed; LeftAlt+a does not.
        xtest.press(alt_l);
        std::thread::sleep(Duration::from_millis(20));
        xtest.release(alt_l);
        assert_eq!(
            wait_event(&listener, &mut pending),
            LinuxHotkeyEvent::SkipAutoStylePressed
        );

        xtest.press(alt_l);
        std::thread::sleep(Duration::from_millis(15));
        xtest.press(key_a);
        xtest.release(key_a);
        std::thread::sleep(Duration::from_millis(15));
        xtest.release(alt_l);
        std::thread::sleep(Duration::from_millis(30));
        assert!(
            listener.drain().is_empty(),
            "LeftAlt+a must not trigger SkipAutoStylePressed"
        );
    }

    #[test]
    #[ignore = "requires an isolated Xvfb display; run under xvfb-run"]
    fn xvfb_reconfigure_while_held_synthesizes_cancel_and_release() {
        let display = current_xvfb_display();
        let (helper, _) = RustConnection::connect(Some(&display)).unwrap();
        let keymap = KeyMap::load(&helper).unwrap();
        let ctrl_kc = keymap.keycodes_for_keysym(XK_CONTROL_L)[0];
        let alt_kc = keymap.keycodes_for_keysym(XK_ALT_L)[0];
        let space_kc = keymap.keycodes_for_keysym(0x20)[0];

        let prefs = minimal_combo_prefs(binding("Space", &["ctrl", "alt"]));
        let listener =
            X11HotkeyListener::start_on_display(Some(display), &prefs, Default::default()).unwrap();
        listener.set_waker(std::thread::current());
        assert!(listener.is_active());

        let mut xtest = XTest::new(&helper);
        let mut pending = VecDeque::new();
        xtest.press(ctrl_kc);
        xtest.press(alt_kc);
        xtest.press(space_kc);

        let LinuxHotkeyEvent::DictationPressed { press_id, .. } =
            wait_event(&listener, &mut pending)
        else {
            panic!("expected DictationPressed");
        };

        listener.sync_preferences(&minimal_combo_prefs(binding("k", &["ctrl", "alt"])));
        assert!(matches!(
            wait_event(&listener, &mut pending),
            LinuxHotkeyEvent::DictationCombined { press_id: id, .. } if id == press_id
        ));
        assert!(matches!(
            wait_event(&listener, &mut pending),
            LinuxHotkeyEvent::DictationReleased { press_id: id, .. } if id == press_id
        ));

        xtest.release(space_kc);
        xtest.release(alt_kc);
        xtest.release(ctrl_kc);
        std::thread::sleep(Duration::from_millis(30));
        assert!(listener.drain().is_empty());
    }

    #[test]
    #[ignore = "spawns and kills its own private Xvfb display"]
    fn xvfb_disconnect_synthesizes_release_and_reports_error() {
        let mut xvfb = PrivateXvfb::spawn();
        let (helper, _) = RustConnection::connect(Some(&xvfb.display)).unwrap();
        let keymap = KeyMap::load(&helper).unwrap();
        let alt_r = keymap.keycodes_for_keysym(XK_ALT_R)[0];

        let prefs = UserPreferences::default_for_profile(&crate::default_linux_platform_profile());
        let listener = X11HotkeyListener::start_on_display(
            Some(xvfb.display.clone()),
            &prefs,
            Default::default(),
        )
        .unwrap();
        listener.set_waker(std::thread::current());
        assert!(listener.is_active());

        let mut xtest = XTest::new(&helper);
        let mut pending = VecDeque::new();
        xtest.press(alt_r);
        let LinuxHotkeyEvent::DictationPressed { press_id, .. } =
            wait_event(&listener, &mut pending)
        else {
            panic!("expected DictationPressed before disconnect");
        };
        std::mem::forget(xtest);
        drop(helper);

        xvfb.kill_now();

        wait_until(
            "disconnect marks listener inactive with x11_disconnected",
            || {
                !listener.is_active()
                    && listener
                        .last_error()
                        .is_some_and(|err| err.code == "x11_disconnected")
            },
        );
        assert!(matches!(
            wait_event(&listener, &mut pending),
            LinuxHotkeyEvent::DictationCombined { press_id: id, .. } if id == press_id
        ));
        assert!(matches!(
            wait_event(&listener, &mut pending),
            LinuxHotkeyEvent::DictationReleased { press_id: id, .. } if id == press_id
        ));
    }

    #[test]
    #[ignore = "requires an isolated Xvfb display; run under xvfb-run"]
    fn xvfb_partial_bad_access_keeps_valid_shortcuts_active_and_honest() {
        let display = current_xvfb_display();
        let (rival, screen) = RustConnection::connect(Some(&display)).unwrap();
        let root = rival.setup().roots[screen].root;
        let keymap = KeyMap::load(&rival).unwrap();
        let ctrl_kc = keymap.keycodes_for_keysym(XK_CONTROL_L)[0];
        let shift_kc = keymap.keycodes_for_keysym(XK_SHIFT_L)[0];
        let key_o = keymap.keycodes_for_keysym(u32::from(b'o'))[0];
        let key_s = keymap.keycodes_for_keysym(u32::from(b's'))[0];
        let alt_r = keymap.keycodes_for_keysym(XK_ALT_R)[0];

        let mask = keymap.canonical_to_x11_mods(MOD_CTRL | MOD_SHIFT);
        rival
            .grab_key(false, root, mask, key_o, GrabMode::ASYNC, GrabMode::ASYNC)
            .unwrap()
            .check()
            .unwrap();

        let mut prefs = minimal_combo_prefs(binding("RightAlt", &[]));
        prefs.open_app_hotkey = Some(binding("o", &["ctrl", "shift"]));
        prefs.switch_style_hotkey = Some(binding("s", &["ctrl", "shift"]));

        let listener =
            X11HotkeyListener::start_on_display(Some(display), &prefs, Default::default()).unwrap();
        listener.set_waker(std::thread::current());

        let status = listener.status();
        assert!(
            listener.is_active(),
            "valid shortcuts must remain active: {status}"
        );
        assert_eq!(status["active"], true);
        assert_eq!(status["partial"], true);
        assert_eq!(status["registeredCount"], 2);
        assert_eq!(status["xi2RawEnabled"], true);
        assert_eq!(
            listener.last_error().as_ref().map(|e| e.code.as_str()),
            Some("x11_grab_conflict")
        );

        let mut xtest = XTest::new(&rival);
        let mut pending = VecDeque::new();

        // Bare dictation and non-conflicting combo grab both work.
        xtest.press(alt_r);
        let LinuxHotkeyEvent::DictationPressed { press_id, .. } =
            wait_event(&listener, &mut pending)
        else {
            panic!("expected bare RightAlt DictationPressed");
        };
        std::thread::sleep(Duration::from_millis(20));
        xtest.release(alt_r);
        assert!(matches!(
            wait_event(&listener, &mut pending),
            LinuxHotkeyEvent::DictationReleased { press_id: id, .. } if id == press_id
        ));

        xtest.press(ctrl_kc);
        xtest.press(shift_kc);
        xtest.press(key_s);
        assert_eq!(
            wait_event(&listener, &mut pending),
            LinuxHotkeyEvent::SwitchStylePressed
        );
        xtest.release(key_s);
        xtest.release(shift_kc);
        xtest.release(ctrl_kc);

        // Conflicting shortcut still reaches rival and never fires in listener.
        while rival.poll_for_event().unwrap().is_some() {}
        xtest.press(ctrl_kc);
        xtest.press(shift_kc);
        xtest.press(key_o);
        xtest.release(key_o);
        xtest.release(shift_kc);
        xtest.release(ctrl_kc);
        let mut rival_got_o = false;
        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline && !rival_got_o {
            if let Some(Event::KeyPress(ev)) = rival.poll_for_event().unwrap() {
                if ev.detail == key_o {
                    rival_got_o = true;
                }
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert!(
            rival_got_o,
            "rival client must continue receiving Ctrl+Shift+O"
        );
        std::thread::sleep(Duration::from_millis(30));
        assert!(listener.drain().is_empty());

        // When only conflicting shortcuts remain, active drops to false and all grabs/XI2 are released.
        let all_conflicting = minimal_combo_prefs(binding("o", &["ctrl", "shift"]));
        listener.sync_preferences(&all_conflicting);
        wait_until("all-conflicting target deactivates cleanly", || {
            let s = listener.status();
            !listener.is_active()
                && s["partial"] == false
                && s["registeredCount"] == 0
                && s["xi2RawEnabled"] == false
                && listener
                    .last_error()
                    .as_ref()
                    .is_some_and(|e| e.code == "x11_grab_conflict")
        });
        // Proof that SwitchStyle's grab was actually released: rival can now grab Ctrl+Shift+S.
        rival
            .grab_key(false, root, mask, key_s, GrabMode::ASYNC, GrabMode::ASYNC)
            .unwrap()
            .check()
            .unwrap();
    }

    #[test]
    #[ignore = "requires an isolated Xvfb display; run under xvfb-run"]
    fn xvfb_rapid_bare_release_before_core_grab_emits_no_false_combined() {
        let display = current_xvfb_display();
        let (helper, _) = RustConnection::connect(Some(&display)).unwrap();
        let keymap = KeyMap::load(&helper).unwrap();
        let alt_r = keymap.keycodes_for_keysym(XK_ALT_R)[0];
        let f9 = keymap.keycodes_for_keysym(0xffc6)[0];

        let mut prefs = minimal_combo_prefs(binding("RightAlt", &[]));
        prefs.open_app_hotkey = Some(binding("F9", &[]));
        let listener =
            X11HotkeyListener::start_on_display(Some(display), &prefs, Default::default()).unwrap();
        listener.set_waker(std::thread::current());
        assert!(listener.is_active(), "status={}", listener.status());

        let mut xtest = XTest::new(&helper);
        let mut pending = VecDeque::new();
        xtest.press(alt_r);
        let LinuxHotkeyEvent::DictationPressed {
            press_id: tap_id, ..
        } = wait_event(&listener, &mut pending)
        else {
            panic!("expected DictationPressed");
        };
        std::thread::sleep(Duration::from_millis(20));

        // Release bare RightAlt and immediately (<8ms) trigger CoreGrab F9.
        xtest.release(alt_r);
        xtest.press(f9);
        xtest.release(f9);

        let first = wait_event(&listener, &mut pending);
        assert!(
            matches!(
                first,
                LinuxHotkeyEvent::DictationReleased { press_id, .. } if press_id == tap_id
            ),
            "expected DictationReleased without DictationCombined, got {first:?}"
        );
        assert_eq!(
            wait_event(&listener, &mut pending),
            LinuxHotkeyEvent::OpenAppPressed
        );
        std::thread::sleep(Duration::from_millis(25));
        assert!(listener.drain().is_empty());
    }

    #[test]
    #[ignore = "spawns its own private Xvfb display to test AltGr/Mod5 keymap"]
    fn xvfb_altgr_mod5_bare_dictation_survives_xkb_state_and_multikey_shift() {
        let xvfb = PrivateXvfb::spawn();
        let (helper, _) = RustConnection::connect(Some(&xvfb.display)).unwrap();
        let initial_map = KeyMap::load(&helper).unwrap();
        let alt_r = initial_map.keycodes_for_keysym(XK_ALT_R)[0];
        let alt_l = initial_map.keycodes_for_keysym(XK_ALT_L)[0];
        let shift_l = initial_map.keycodes_for_keysym(XK_SHIFT_L)[0];

        // Remap physical RightAlt to ISO_Level3_Shift on Mod5 (AltGr layout).
        helper
            .change_keyboard_mapping(1, alt_r, 1, &[XK_ISO_LEVEL3_SHIFT])
            .unwrap()
            .check()
            .unwrap();
        let mm = helper.get_modifier_mapping().unwrap().reply().unwrap();
        let per_mod = mm.keycodes.len() / 8;
        let mut rows: Vec<Vec<u8>> = (0..8)
            .map(|row| {
                mm.keycodes[row * per_mod..(row + 1) * per_mod]
                    .iter()
                    .copied()
                    .filter(|&kc| kc != 0 && kc != alt_r)
                    .collect()
            })
            .collect();
        rows[7].push(alt_r);
        let new_per = rows.iter().map(Vec::len).max().unwrap_or(1);
        let mut flat = vec![0u8; 8 * new_per];
        for (row_idx, row) in rows.iter().enumerate() {
            for (col, &kc) in row.iter().enumerate() {
                flat[row_idx * new_per + col] = kc;
            }
        }
        assert_eq!(
            helper
                .set_modifier_mapping(&flat)
                .unwrap()
                .reply()
                .unwrap()
                .status,
            xproto::MappingStatus::SUCCESS
        );

        let remapped = KeyMap::load(&helper).unwrap();
        assert!(remapped.keycodes_for_keysym(XK_ALT_R).contains(&alt_r));
        assert_eq!(remapped.level3_mask, u16::from(ModMask::M5));
        assert_eq!(
            remapped.modifier_bits_for_keycode(alt_r),
            u16::from(ModMask::M5)
        );

        let prefs = UserPreferences::default_for_profile(&crate::default_linux_platform_profile());
        let listener = X11HotkeyListener::start_on_display(
            Some(xvfb.display.clone()),
            &prefs,
            Default::default(),
        )
        .unwrap();
        listener.set_waker(std::thread::current());
        assert!(listener.is_active(), "status={}", listener.status());

        let mut xtest = XTest::new(&helper);
        let mut pending = VecDeque::new();

        // 1. Holding AltGr (Mod5) must not falsely release on XkbStateNotify(Mod5), and
        // tapping Shift_L while holding AltGr must emit Translation without cancelling Dictation.
        xtest.press(alt_r);
        let LinuxHotkeyEvent::DictationPressed { press_id, .. } =
            wait_event(&listener, &mut pending)
        else {
            panic!("expected AltGr DictationPressed");
        };
        std::thread::sleep(Duration::from_millis(35));
        assert!(
            listener.drain().is_empty(),
            "XkbStateNotify(Mod5) must not falsely release bare AltGr"
        );

        xtest.press(shift_l);
        assert!(matches!(
            wait_event(&listener, &mut pending),
            LinuxHotkeyEvent::TranslationPressed { pressed: true, .. }
        ));
        std::thread::sleep(Duration::from_millis(20));
        xtest.release(shift_l);
        assert!(matches!(
            wait_event(&listener, &mut pending),
            LinuxHotkeyEvent::TranslationPressed { pressed: false, .. }
        ));
        std::thread::sleep(Duration::from_millis(20));
        assert!(listener.drain().is_empty());

        xtest.release(alt_r);
        assert!(matches!(
            wait_event(&listener, &mut pending),
            LinuxHotkeyEvent::DictationReleased { press_id: id, .. } if id == press_id
        ));

        // 2. When AltGr is not a bare dictation key, holding AltGr (Mod5) must stay in
        // held_modifiers across XkbStateNotify(Mod5) and suppress bare Shift / LeftAlt triggers.
        let mut combo_prefs = minimal_combo_prefs(binding("Space", &["ctrl", "alt"]));
        combo_prefs.translation_hotkey = binding("Shift", &[]);
        combo_prefs.skip_auto_style_hotkey = binding("LeftAlt", &[]);
        listener.sync_preferences(&combo_prefs);
        wait_until("rebound AltGr-unused preferences applied", || {
            listener.is_active() && listener.status()["registeredCount"] == 3
        });

        xtest.press(alt_r);
        std::thread::sleep(Duration::from_millis(30));
        xtest.press(shift_l);
        std::thread::sleep(Duration::from_millis(15));
        xtest.release(shift_l);
        xtest.press(alt_l);
        std::thread::sleep(Duration::from_millis(15));
        xtest.release(alt_l);
        std::thread::sleep(Duration::from_millis(15));
        xtest.release(alt_r);
        std::thread::sleep(Duration::from_millis(30));
        assert!(
            listener.drain().is_empty(),
            "AltGr+Shift and AltGr+LeftAlt must not falsely trigger bare shortcuts"
        );
    }
}
