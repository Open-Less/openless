//! Comprehensive state-machine and integration tests for macOS `Fn + Space`
//! toggle Voice Q&A hotkey arbitration (Stage 3).
#![allow(dead_code)]

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

use openless_core::DictationHotkeyEdge;

#[path = "../../../app/hosts/profiles/mod.rs"]
mod host_profiles;

mod types {
    pub use openless_core::shared_types::{HotkeyMode, HotkeyTrigger, ShortcutBinding};
}

#[path = "../src/shortcut_binding.rs"]
mod shortcut_binding;

mod macos_dictation_key {
    pub const PRIMARY: &str = "MacDictationKey";
}

static TEST_RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

fn test_runtime() -> &'static tokio::runtime::Runtime {
    TEST_RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_time()
            .build()
            .expect("build persistent tokio runtime for voice_qa_hotkey tests")
    })
}

extern crate self as tauri;

pub mod async_runtime {
    pub fn spawn<F>(future: F) -> tokio::task::JoinHandle<F::Output>
    where
        F: std::future::Future + Send + 'static,
        F::Output: Send + 'static,
    {
        crate::test_runtime().spawn(future)
    }
}

#[path = "support/translation_ask_host.rs"]
mod ask_window;

static SECURE_INPUT_ENABLED: AtomicBool = AtomicBool::new(false);

mod unicode_keystroke {
    use std::sync::atomic::Ordering;

    pub fn is_secure_input_enabled() -> bool {
        super::SECURE_INPUT_ENABLED.load(Ordering::Acquire)
    }
}

use openless_macos_lib::combo_hotkey;

mod build_identity {
    pub(crate) fn ask_anything_available() -> bool {
        true
    }

    pub(crate) fn platform_profile() -> openless_core::PlatformProfile {
        crate::host_profiles::HostProfiles::macos(false)
    }
}

mod hotkey {
    pub use openless_macos_lib::hotkey::{HotkeyCombinedEdge, HotkeyEvent};
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_PRESS_ID: AtomicU64 = AtomicU64::new(1);

    pub fn next_press_id() -> u64 {
        NEXT_PRESS_ID.fetch_add(1, Ordering::Relaxed)
    }
}

#[path = "../src/side_aware_combo.rs"]
mod side_aware_combo;

use ask_window::hotkey::{
    abort_fn_companion, can_buffer_space, finish_voice_qa, keyboard_edge, reset_physical_state,
    set_binding, set_suspended, voice_qa_is_active, Availability, Disposition, FnCommit,
    VoiceQaGestureAction,
};
use types::{HotkeyMode, ShortcutBinding};

const KEY_A: u16 = 0;
const KEY_D: u16 = 2;
const KEY_SPACE: u16 = 49;
const KEY_ESC: u16 = 53;
const KEY_LEFT_CMD: u16 = 55;
const KEY_LEFT_SHIFT: u16 = 56;
const KEY_LEFT_CTRL: u16 = 59;
const KEY_RIGHT_OPTION: u16 = 61;
const KEY_FN: u16 = 63;
const KEY_ARROW_UP: u16 = 126;

struct Harness {
    desktop: Arc<ask_window::Desktop>,
    lock: Mutex<()>,
}

static HARNESS: OnceLock<Harness> = OnceLock::new();

struct HarnessGuard {
    _lock: std::sync::MutexGuard<'static, ()>,
}

impl Drop for HarnessGuard {
    fn drop(&mut self) {
        SECURE_INPUT_ENABLED.store(false, Ordering::Release);
        set_suspended(false);
        finish_voice_qa(None);
        reset_physical_state();
    }
}

fn acquire_harness() -> (HarnessGuard, Arc<ask_window::Desktop>) {
    let harness = HARNESS.get_or_init(|| {
        let desktop = Arc::new(ask_window::Desktop::default());
        ask_window::install_test_runtime(&desktop);
        Harness {
            desktop,
            lock: Mutex::new(()),
        }
    });
    let guard = harness
        .lock
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    SECURE_INPUT_ENABLED.store(false, Ordering::Release);
    ask_window::set_test_foreground_pid(Some(4242));
    set_suspended(false);
    reset_physical_state();
    finish_voice_qa(None);
    harness.desktop.ports.set_ordinary_dictation_active(false);
    settle_async();
    harness.desktop.reset_records();
    (HarnessGuard { _lock: guard }, Arc::clone(&harness.desktop))
}

fn fn_binding() -> ShortcutBinding {
    ShortcutBinding {
        primary: "Fn".into(),
        modifiers: vec![],
    }
}

fn right_option_binding() -> ShortcutBinding {
    ShortcutBinding {
        primary: "RightOption".into(),
        modifiers: vec![],
    }
}

fn left_control_binding() -> ShortcutBinding {
    ShortcutBinding {
        primary: "LeftControl".into(),
        modifiers: vec![],
    }
}

fn cmd_shift_d_binding() -> ShortcutBinding {
    ShortcutBinding {
        primary: "D".into(),
        modifiers: vec!["cmd".into(), "shift".into()],
    }
}

fn settle_async() {
    std::thread::sleep(Duration::from_millis(25));
}

fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if pred() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    pred()
}

fn wait_for_voice_qa_count(desktop: &ask_window::Desktop, count: usize) -> Vec<VoiceQaGestureAction> {
    assert!(
        wait_until(Duration::from_millis(500), || {
            desktop.voice_qa_actions().len() >= count
        }),
        "timed out waiting for {count} voice Q&A actions, got {:?}",
        desktop.voice_qa_actions()
    );
    desktop.voice_qa_actions()
}

fn wait_for_dictation_edges(
    desktop: &ask_window::Desktop,
    count: usize,
) -> Vec<(DictationHotkeyEdge, Option<FnCommit>)> {
    assert!(
        wait_until(Duration::from_millis(500), || {
            desktop.ports.dictation_edges().len() >= count
        }),
        "timed out waiting for {count} dictation edges, got {:?}",
        desktop.ports.dictation_edges()
    );
    desktop.ports.dictation_edges()
}

// 1. Fn↓ Space↓ Space↑ Fn↑ Fn↓ Fn↑ -> 1 Start, 1 StopAndSubmit, 0 ordinary dictation edges
#[test]
fn standard_release_order_starts_and_second_fn_stops_without_ordinary_dictation() {
    let (_guard, desktop) = acquire_harness();

    for mode in [HotkeyMode::Auto, HotkeyMode::Hold, HotkeyMode::Toggle] {
        reset_physical_state();
        finish_voice_qa(None);
        desktop.reset_records();
        assert_eq!(set_binding(&fn_binding(), mode), Availability::Available);
        assert!(can_buffer_space());

        assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
        assert_eq!(
            keyboard_edge(KEY_SPACE, true, false, false),
            Disposition::Consume
        );
        assert!(voice_qa_is_active());
        assert!(!can_buffer_space());

        let actions = wait_for_voice_qa_count(&desktop, 1);
        let gesture_id = match actions[0] {
            VoiceQaGestureAction::Start { gesture_id } => gesture_id,
            other => panic!("expected Start, got {other:?}"),
        };

        // Release Space then Fn: recording MUST stay active (no StopAndSubmit).
        assert_eq!(
            keyboard_edge(KEY_SPACE, false, false, false),
            Disposition::Consume
        );
        assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
        settle_async();
        assert_eq!(desktop.voice_qa_actions().len(), 1);
        assert!(voice_qa_is_active());
        assert!(desktop.ports.dictation_edges().is_empty());

        // Second Fn press stops recording and submits; matching release is absorbed.
        assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
        assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);

        let actions = wait_for_voice_qa_count(&desktop, 2);
        assert_eq!(
            actions,
            vec![
                VoiceQaGestureAction::Start { gesture_id },
                VoiceQaGestureAction::StopAndSubmit { gesture_id },
            ]
        );

        // Wait past FN_GRACE (150ms) to prove no delayed ordinary Fn dictation fires.
        std::thread::sleep(Duration::from_millis(180));
        assert!(
            desktop.ports.dictation_edges().is_empty(),
            "mode={mode:?} leaked ordinary dictation edges: {:?}",
            desktop.ports.dictation_edges()
        );
        assert_eq!(desktop.open_call_count(), 0);

        finish_voice_qa(Some(gesture_id));
        assert!(!voice_qa_is_active());
    }
}

// 2. Reverse release order: Fn↓ Space↓ Fn↑ Space↑ Fn↓ Fn↑
#[test]
fn reverse_release_order_arms_only_after_both_keys_released() {
    let (_guard, desktop) = acquire_harness();
    assert_eq!(
        set_binding(&fn_binding(), HotkeyMode::Auto),
        Availability::Available
    );

    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, false, false),
        Disposition::Consume
    );
    let gesture_id = match wait_for_voice_qa_count(&desktop, 1)[0] {
        VoiceQaGestureAction::Start { gesture_id } => gesture_id,
        other => panic!("expected Start, got {other:?}"),
    };

    // Release Fn FIRST, then Space.
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    settle_async();
    assert_eq!(desktop.voice_qa_actions().len(), 1);
    assert_eq!(
        keyboard_edge(KEY_SPACE, false, false, false),
        Disposition::Consume
    );
    settle_async();
    assert_eq!(desktop.voice_qa_actions().len(), 1);
    assert!(voice_qa_is_active());

    // Now armed: fresh Fn↓ stops and submits.
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);

    let actions = wait_for_voice_qa_count(&desktop, 2);
    assert_eq!(
        actions,
        vec![
            VoiceQaGestureAction::Start { gesture_id },
            VoiceQaGestureAction::StopAndSubmit { gesture_id },
        ]
    );
    std::thread::sleep(Duration::from_millis(180));
    assert!(desktop.ports.dictation_edges().is_empty());
}

// 3. Premature re-press before full release: Fn↓ Space↓ Fn↑ Fn↓ Space↑ stays recording
#[test]
fn premature_fn_repress_before_space_release_does_not_stop() {
    let (_guard, desktop) = acquire_harness();
    assert_eq!(
        set_binding(&fn_binding(), HotkeyMode::Auto),
        Availability::Available
    );

    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, false, false),
        Disposition::Consume
    );
    let gesture_id = match wait_for_voice_qa_count(&desktop, 1)[0] {
        VoiceQaGestureAction::Start { gesture_id } => gesture_id,
        other => panic!("expected Start, got {other:?}"),
    };

    // Release Fn first, then press Fn again while Space is STILL held!
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_SPACE, false, false, false),
        Disposition::Consume
    );
    settle_async();
    // Still in RecordingAwaitRelease (Fn is down); must have 0 StopAndSubmit.
    assert_eq!(
        desktop.voice_qa_actions(),
        vec![VoiceQaGestureAction::Start { gesture_id }]
    );

    // Releasing Fn now arms recording (still 0 StopAndSubmit).
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    settle_async();
    assert_eq!(
        desktop.voice_qa_actions(),
        vec![VoiceQaGestureAction::Start { gesture_id }]
    );

    // Now a fresh Fn↓ triggers StopAndSubmit.
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    let actions = wait_for_voice_qa_count(&desktop, 2);
    assert_eq!(
        actions,
        vec![
            VoiceQaGestureAction::Start { gesture_id },
            VoiceQaGestureAction::StopAndSubmit { gesture_id },
        ]
    );
    assert!(desktop.ports.dictation_edges().is_empty());
}

// 4. Key repeats on Fn and Space during RecordingAwaitRelease, RecordingArmed, Finalizing
#[test]
fn key_repeats_and_unrelated_keys_in_armed_behave_cleanly() {
    let (_guard, desktop) = acquire_harness();
    assert_eq!(
        set_binding(&fn_binding(), HotkeyMode::Auto),
        Availability::Available
    );

    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, false, false),
        Disposition::Consume
    );
    let gesture_id = match wait_for_voice_qa_count(&desktop, 1)[0] {
        VoiceQaGestureAction::Start { gesture_id } => gesture_id,
        other => panic!("expected Start, got {other:?}"),
    };

    // Repeats during RecordingAwaitRelease do not duplicate Start or trigger Stop.
    for _ in 0..4 {
        assert_eq!(
            keyboard_edge(KEY_SPACE, true, true, false),
            Disposition::Consume
        );
        assert_eq!(keyboard_edge(KEY_FN, true, true, false), Disposition::Pass);
    }
    assert_eq!(
        keyboard_edge(KEY_SPACE, false, false, false),
        Disposition::Consume
    );
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    settle_async();
    assert_eq!(desktop.voice_qa_actions().len(), 1);

    // During RecordingArmed: Fn repeat is ignored; Space/letters/arrows/other modifiers are Stock.
    assert_eq!(keyboard_edge(KEY_FN, true, true, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, false, false),
        Disposition::Stock
    );
    assert_eq!(
        keyboard_edge(KEY_SPACE, false, false, false),
        Disposition::Stock
    );
    assert_eq!(keyboard_edge(KEY_A, true, false, false), Disposition::Stock);
    assert_eq!(
        keyboard_edge(KEY_A, false, false, false),
        Disposition::Stock
    );
    assert_eq!(
        keyboard_edge(KEY_ARROW_UP, true, false, false),
        Disposition::Stock
    );
    assert_eq!(
        keyboard_edge(KEY_ARROW_UP, false, false, false),
        Disposition::Stock
    );
    assert_eq!(
        keyboard_edge(KEY_LEFT_CMD, true, false, false),
        Disposition::Stock
    );
    // Cmd+Fn while RecordingArmed must NOT stop recording (modifiers != FN).
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_LEFT_CMD, false, false, false),
        Disposition::Stock
    );
    settle_async();
    assert_eq!(desktop.voice_qa_actions().len(), 1);

    // Clean Fn↓ stops; repeats in Finalizing do not duplicate StopAndSubmit.
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(keyboard_edge(KEY_FN, true, true, false), Disposition::Pass);
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    let actions = wait_for_voice_qa_count(&desktop, 2);
    assert_eq!(
        actions,
        vec![
            VoiceQaGestureAction::Start { gesture_id },
            VoiceQaGestureAction::StopAndSubmit { gesture_id },
        ]
    );
    assert!(desktop.ports.dictation_edges().is_empty());
}

// 5. Long hold of Fn + Space -> releasing after hold does NOT stop
#[test]
fn long_hold_of_fn_space_release_does_not_stop() {
    let (_guard, desktop) = acquire_harness();
    assert_eq!(
        set_binding(&fn_binding(), HotkeyMode::Hold),
        Availability::Available
    );

    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, false, false),
        Disposition::Consume
    );
    let gesture_id = match wait_for_voice_qa_count(&desktop, 1)[0] {
        VoiceQaGestureAction::Start { gesture_id } => gesture_id,
        other => panic!("expected Start, got {other:?}"),
    };

    // Hold beyond FN_GRACE (150ms) before releasing.
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, true, false),
        Disposition::Consume
    );
    assert_eq!(
        keyboard_edge(KEY_SPACE, false, false, false),
        Disposition::Consume
    );
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    settle_async();

    assert!(voice_qa_is_active());
    assert_eq!(
        desktop.voice_qa_actions(),
        vec![VoiceQaGestureAction::Start { gesture_id }]
    );
    assert!(desktop.ports.dictation_edges().is_empty());

    // Subsequent Fn↓ stops.
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    let actions = wait_for_voice_qa_count(&desktop, 2);
    assert_eq!(
        actions,
        vec![
            VoiceQaGestureAction::Start { gesture_id },
            VoiceQaGestureAction::StopAndSubmit { gesture_id },
        ]
    );
}

// 6. Rapid repeated Fn presses during Finalizing -> only 1 StopAndSubmit;
//    finish_voice_qa while Fn still down absorbs matching Fn↑ cleanly.
#[test]
fn rapid_fn_presses_during_finalizing_emit_single_stop_and_finish_resets_cleanly() {
    let (_guard, desktop) = acquire_harness();
    assert_eq!(
        set_binding(&fn_binding(), HotkeyMode::Auto),
        Availability::Available
    );

    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, false, false),
        Disposition::Consume
    );
    let gesture_id = match wait_for_voice_qa_count(&desktop, 1)[0] {
        VoiceQaGestureAction::Start { gesture_id } => gesture_id,
        other => panic!("expected Start, got {other:?}"),
    };
    assert_eq!(
        keyboard_edge(KEY_SPACE, false, false, false),
        Disposition::Consume
    );
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);

    // First stop press enters Finalizing.
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    // Rapid extra Fn taps while Finalizing must all be absorbed.
    for _ in 0..3 {
        assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
        assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    }
    settle_async();
    assert_eq!(
        desktop.voice_qa_actions(),
        vec![
            VoiceQaGestureAction::Start { gesture_id },
            VoiceQaGestureAction::StopAndSubmit { gesture_id },
        ]
    );
    assert!(desktop.ports.dictation_edges().is_empty());

    // Stale gesture_id does not unlock Finalizing.
    finish_voice_qa(Some(gesture_id + 100));
    assert!(voice_qa_is_active());

    // Press Fn while Finalizing, then Stage 4 calls finish_voice_qa before Fn↑ arrives.
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    finish_voice_qa(Some(gesture_id));
    assert!(!voice_qa_is_active());
    // Matching Fn↑ must still be absorbed and never trigger ordinary Fn dictation!
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    std::thread::sleep(Duration::from_millis(180));
    assert!(desktop.ports.dictation_edges().is_empty());
}

// 7. Ordinary Fn dictation (tap and hold without Space) works identically
#[test]
fn ordinary_fn_dictation_tap_and_hold_preserved() {
    let (_guard, desktop) = acquire_harness();

    // Quick tap in Auto mode.
    assert_eq!(
        set_binding(&fn_binding(), HotkeyMode::Auto),
        Availability::Available
    );
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    std::thread::sleep(Duration::from_millis(40));
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    let edges = wait_for_dictation_edges(&desktop, 2);
    assert!(matches!(
        edges[0],
        (DictationHotkeyEdge::Pressed { .. }, Some(FnCommit::ReleasedTap))
    ));
    assert!(matches!(edges[1], (DictationHotkeyEdge::Released { .. }, None)));
    assert!(desktop.voice_qa_actions().is_empty());

    // Hold beyond FN_GRACE in Hold mode.
    desktop.reset_records();
    assert_eq!(
        set_binding(&fn_binding(), HotkeyMode::Hold),
        Availability::Available
    );
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    std::thread::sleep(Duration::from_millis(190));
    let held_edges = wait_for_dictation_edges(&desktop, 1);
    assert!(matches!(
        held_edges[0],
        (DictationHotkeyEdge::Pressed { .. }, Some(FnCommit::Held))
    ));
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    let all_edges = wait_for_dictation_edges(&desktop, 2);
    assert!(matches!(
        all_edges[1],
        (DictationHotkeyEdge::Released { .. }, None)
    ));
    assert!(desktop.voice_qa_actions().is_empty());
}

// 8. Ordinary Space, other modifier combos, and Fn function-layer keys preserved
#[test]
fn ordinary_space_other_modifier_combos_and_fn_companion_keys_preserved() {
    let (_guard, desktop) = acquire_harness();
    assert_eq!(
        set_binding(&fn_binding(), HotkeyMode::Auto),
        Availability::Available
    );

    // Bare Space press/repeat/release.
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, false, false),
        Disposition::Stock
    );
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, true, false),
        Disposition::Stock
    );
    assert_eq!(
        keyboard_edge(KEY_SPACE, false, false, false),
        Disposition::Stock
    );

    // Cmd+Space, Ctrl+Space, Shift+Space.
    for mod_key in [KEY_LEFT_CMD, KEY_LEFT_CTRL, KEY_LEFT_SHIFT] {
        assert_eq!(keyboard_edge(mod_key, true, false, false), Disposition::Stock);
        assert_eq!(
            keyboard_edge(KEY_SPACE, true, false, false),
            Disposition::Stock
        );
        assert_eq!(
            keyboard_edge(KEY_SPACE, false, false, false),
            Disposition::Stock
        );
        assert_eq!(
            keyboard_edge(mod_key, false, false, false),
            Disposition::Stock
        );
    }

    // Fn + Cmd + Space must NOT trigger Voice Q&A.
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_LEFT_CMD, true, false, false),
        Disposition::Stock
    );
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, false, false),
        Disposition::Stock
    );
    assert_eq!(
        keyboard_edge(KEY_SPACE, false, false, false),
        Disposition::Stock
    );
    assert_eq!(
        keyboard_edge(KEY_LEFT_CMD, false, false, false),
        Disposition::Stock
    );
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);

    // Fn + auxiliary function key (brightness/volume/media) via abort_fn_companion then Space.
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    abort_fn_companion();
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, false, false),
        Disposition::Stock
    );
    assert_eq!(
        keyboard_edge(KEY_SPACE, false, false, false),
        Disposition::Stock
    );
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);

    // Space held BEFORE Fn never becomes a Voice Q&A chord.
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, false, false),
        Disposition::Stock
    );
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, true, false),
        Disposition::Stock
    );
    assert_eq!(
        keyboard_edge(KEY_SPACE, false, false, false),
        Disposition::Stock
    );
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);

    settle_async();
    assert!(desktop.voice_qa_actions().is_empty());
    assert!(!voice_qa_is_active());
}

// 9. Fn held >= FN_GRACE (150ms) before Space when dictation binding is Fn upgrades cleanly to
// Voice Q&A by cancelling the just-started ordinary dictation via Combined edge.
#[test]
fn fn_held_past_grace_before_space_upgrades_to_voice_qa_and_cancels_ordinary_dictation() {
    let (_guard, desktop) = acquire_harness();
    for mode in [HotkeyMode::Hold, HotkeyMode::Auto, HotkeyMode::Toggle] {
        reset_physical_state();
        finish_voice_qa(None);
        desktop.reset_records();
        desktop.ports.set_ordinary_dictation_active(false);
        assert_eq!(set_binding(&fn_binding(), mode), Availability::Available);

        assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
        std::thread::sleep(Duration::from_millis(180));

        // Ordinary Fn dictation has already committed after FN_GRACE.
        let edges = wait_for_dictation_edges(&desktop, 1);
        assert!(matches!(
            edges[0],
            (DictationHotkeyEdge::Pressed { .. }, Some(FnCommit::Held))
        ));
        desktop.ports.set_ordinary_dictation_active(true);

        // Pressing Space while still holding that same Fn press upgrades to Voice Q&A,
        // cancelling the just-started ordinary dictation with Combined.
        assert_eq!(
            keyboard_edge(KEY_SPACE, true, false, false),
            Disposition::Consume
        );
        assert!(voice_qa_is_active());

        let edges = wait_for_dictation_edges(&desktop, 2);
        assert!(matches!(
            edges[1],
            (DictationHotkeyEdge::Combined { .. }, None)
        ));
        let actions = wait_for_voice_qa_count(&desktop, 1);
        let gesture_id = match actions[0] {
            VoiceQaGestureAction::Start { gesture_id } => gesture_id,
            other => panic!("expected Start, got {other:?}"),
        };

        // Releasing Space and Fn arms recording; pressing Fn again stops and submits.
        assert_eq!(
            keyboard_edge(KEY_SPACE, false, false, false),
            Disposition::Consume
        );
        assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
        settle_async();
        assert_eq!(desktop.voice_qa_actions().len(), 1);

        assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
        assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
        let actions = wait_for_voice_qa_count(&desktop, 2);
        assert_eq!(
            actions,
            vec![
                VoiceQaGestureAction::Start { gesture_id },
                VoiceQaGestureAction::StopAndSubmit { gesture_id },
            ]
        );
        finish_voice_qa(Some(gesture_id));
    }
}

// 10. Busy (ordinary_dictation_is_active() == true) blocks Voice Q&A
#[test]
fn busy_ordinary_dictation_blocks_voice_qa() {
    let (_guard, desktop) = acquire_harness();
    desktop.ports.set_ordinary_dictation_active(true);

    for binding in [fn_binding(), right_option_binding()] {
        reset_physical_state();
        finish_voice_qa(None);
        desktop.reset_records();
        assert_eq!(set_binding(&binding, HotkeyMode::Auto), Availability::Available);

        let _ = keyboard_edge(KEY_FN, true, false, false);
        assert_eq!(
            keyboard_edge(KEY_SPACE, true, false, false),
            Disposition::Stock
        );
        assert_eq!(
            keyboard_edge(KEY_SPACE, false, false, false),
            Disposition::Stock
        );
        let _ = keyboard_edge(KEY_FN, false, false, false);
        settle_async();

        assert!(!voice_qa_is_active());
        assert!(desktop.voice_qa_actions().is_empty());
        assert_eq!(desktop.open_call_count(), 0);
    }
}

// 11. Esc during RecordingAwaitRelease, RecordingArmed, and Finalizing cancels cleanly
#[test]
fn escape_cancels_in_every_active_state_and_allows_subsequent_start() {
    let (_guard, desktop) = acquire_harness();
    assert_eq!(
        set_binding(&fn_binding(), HotkeyMode::Auto),
        Availability::Available
    );

    // 11a: Esc during RecordingAwaitRelease (while Fn and Space are still physically down).
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, false, false),
        Disposition::Consume
    );
    let id1 = match wait_for_voice_qa_count(&desktop, 1)[0] {
        VoiceQaGestureAction::Start { gesture_id } => gesture_id,
        other => panic!("expected Start, got {other:?}"),
    };
    assert_eq!(
        keyboard_edge(KEY_ESC, true, false, false),
        Disposition::Consume
    );
    assert_eq!(
        keyboard_edge(KEY_ESC, true, true, false),
        Disposition::Consume
    );
    assert_eq!(
        keyboard_edge(KEY_ESC, false, false, false),
        Disposition::Consume
    );
    assert!(!voice_qa_is_active());
    // Releasing Space balances the consumed Space↓; releasing Fn is absorbed cleanly.
    assert_eq!(
        keyboard_edge(KEY_SPACE, false, false, false),
        Disposition::Consume
    );
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    assert_eq!(
        wait_for_voice_qa_count(&desktop, 2),
        vec![
            VoiceQaGestureAction::Start { gesture_id: id1 },
            VoiceQaGestureAction::Cancel { gesture_id: id1 },
        ]
    );
    assert!(desktop.ports.dictation_edges().is_empty());

    // 11b: Esc during RecordingArmed.
    desktop.reset_records();
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, false, false),
        Disposition::Consume
    );
    let id2 = match wait_for_voice_qa_count(&desktop, 1)[0] {
        VoiceQaGestureAction::Start { gesture_id } => gesture_id,
        other => panic!("expected Start, got {other:?}"),
    };
    assert_eq!(
        keyboard_edge(KEY_SPACE, false, false, false),
        Disposition::Consume
    );
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_ESC, true, false, false),
        Disposition::Consume
    );
    assert_eq!(
        keyboard_edge(KEY_ESC, false, false, false),
        Disposition::Consume
    );
    assert!(!voice_qa_is_active());
    assert_eq!(
        wait_for_voice_qa_count(&desktop, 2),
        vec![
            VoiceQaGestureAction::Start { gesture_id: id2 },
            VoiceQaGestureAction::Cancel { gesture_id: id2 },
        ]
    );

    // 11c: Esc during Finalizing.
    desktop.reset_records();
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, false, false),
        Disposition::Consume
    );
    let id3 = match wait_for_voice_qa_count(&desktop, 1)[0] {
        VoiceQaGestureAction::Start { gesture_id } => gesture_id,
        other => panic!("expected Start, got {other:?}"),
    };
    assert_eq!(
        keyboard_edge(KEY_SPACE, false, false, false),
        Disposition::Consume
    );
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    let _ = wait_for_voice_qa_count(&desktop, 2);

    assert_eq!(
        keyboard_edge(KEY_ESC, true, false, false),
        Disposition::Consume
    );
    assert_eq!(
        keyboard_edge(KEY_ESC, false, false, false),
        Disposition::Consume
    );
    assert!(!voice_qa_is_active());
    assert_eq!(
        wait_for_voice_qa_count(&desktop, 3),
        vec![
            VoiceQaGestureAction::Start { gesture_id: id3 },
            VoiceQaGestureAction::StopAndSubmit { gesture_id: id3 },
            VoiceQaGestureAction::Cancel { gesture_id: id3 },
        ]
    );

    // Subsequent Fn + Space starts cleanly after Esc.
    desktop.reset_records();
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, false, false),
        Disposition::Consume
    );
    assert!(voice_qa_is_active());
    let actions = wait_for_voice_qa_count(&desktop, 1);
    assert!(matches!(actions[0], VoiceQaGestureAction::Start { .. }));
    assert!(desktop.ports.dictation_edges().is_empty());
}

// 12. reset_physical_state() / disabled / set_suspended(true) cancel active Voice Q&A cleanly
#[test]
fn reset_disabled_and_suspended_cancel_active_voice_qa_without_stuck_keys() {
    let (_guard, desktop) = acquire_harness();
    assert_eq!(
        set_binding(&fn_binding(), HotkeyMode::Auto),
        Availability::Available
    );

    // 12a: reset_physical_state()
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, false, false),
        Disposition::Consume
    );
    let id1 = match wait_for_voice_qa_count(&desktop, 1)[0] {
        VoiceQaGestureAction::Start { gesture_id } => gesture_id,
        other => panic!("expected Start, got {other:?}"),
    };
    reset_physical_state();
    assert!(!voice_qa_is_active());
    assert_eq!(
        wait_for_voice_qa_count(&desktop, 2),
        vec![
            VoiceQaGestureAction::Start { gesture_id: id1 },
            VoiceQaGestureAction::Cancel { gesture_id: id1 },
        ]
    );

    // 12b: set_suspended(true)
    desktop.reset_records();
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, false, false),
        Disposition::Consume
    );
    let id2 = match wait_for_voice_qa_count(&desktop, 1)[0] {
        VoiceQaGestureAction::Start { gesture_id } => gesture_id,
        other => panic!("expected Start, got {other:?}"),
    };
    assert_eq!(
        keyboard_edge(KEY_SPACE, false, false, false),
        Disposition::Consume
    );
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    set_suspended(true);
    assert!(!voice_qa_is_active());
    assert!(!can_buffer_space());
    assert_eq!(
        wait_for_voice_qa_count(&desktop, 2),
        vec![
            VoiceQaGestureAction::Start { gesture_id: id2 },
            VoiceQaGestureAction::Cancel { gesture_id: id2 },
        ]
    );
    set_suspended(false);
    assert!(can_buffer_space());

    // 12c: disabled == true (e.g. shortcut recording mode)
    desktop.reset_records();
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, false, false),
        Disposition::Consume
    );
    let id3 = match wait_for_voice_qa_count(&desktop, 1)[0] {
        VoiceQaGestureAction::Start { gesture_id } => gesture_id,
        other => panic!("expected Start, got {other:?}"),
    };
    assert_eq!(
        keyboard_edge(KEY_SPACE, false, false, false),
        Disposition::Consume
    );
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    let _ = keyboard_edge(KEY_A, true, false, true);
    let _ = keyboard_edge(KEY_A, false, false, true);
    assert!(!voice_qa_is_active());
    assert_eq!(
        wait_for_voice_qa_count(&desktop, 2),
        vec![
            VoiceQaGestureAction::Start { gesture_id: id3 },
            VoiceQaGestureAction::Cancel { gesture_id: id3 },
        ]
    );

    // No stuck keys: fresh Fn + Space starts cleanly.
    desktop.reset_records();
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, false, false),
        Disposition::Consume
    );
    assert!(voice_qa_is_active());
    assert!(matches!(
        wait_for_voice_qa_count(&desktop, 1)[0],
        VoiceQaGestureAction::Start { .. }
    ));
}

// 13. Non-Fn ordinary dictation bindings (RightOption, LeftControl, Cmd+Shift+D, Unbound)
#[test]
fn non_fn_ordinary_dictation_bindings_support_fn_space_and_preserve_ordinary_keys() {
    let (_guard, desktop) = acquire_harness();

    for (binding, mode) in [
        (right_option_binding(), HotkeyMode::Hold),
        (left_control_binding(), HotkeyMode::Auto),
        (cmd_shift_d_binding(), HotkeyMode::Toggle),
        (
            ShortcutBinding {
                primary: "".into(),
                modifiers: vec![],
            },
            HotkeyMode::Auto,
        ),
    ] {
        reset_physical_state();
        finish_voice_qa(None);
        desktop.reset_records();
        let _ = set_binding(&binding, mode);
        assert!(
            can_buffer_space(),
            "can_buffer_space should be true in Idle for binding={binding:?}"
        );

        // Fn + Space starts Voice Q&A even when Fn is held cleanly for >150ms (binding != Fn).
        assert_eq!(
            keyboard_edge(KEY_FN, true, false, false),
            Disposition::Stock
        );
        assert_eq!(
            keyboard_edge(KEY_SPACE, true, false, false),
            Disposition::Consume
        );
        assert!(voice_qa_is_active());
        assert!(!can_buffer_space());
        let gesture_id = match wait_for_voice_qa_count(&desktop, 1)[0] {
            VoiceQaGestureAction::Start { gesture_id } => gesture_id,
            other => panic!("expected Start for {binding:?}, got {other:?}"),
        };

        assert_eq!(
            keyboard_edge(KEY_SPACE, false, false, false),
            Disposition::Consume
        );
        assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
        settle_async();
        assert_eq!(desktop.voice_qa_actions().len(), 1);

        // Second Fn stops Voice Q&A.
        assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
        assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
        assert_eq!(
            wait_for_voice_qa_count(&desktop, 2),
            vec![
                VoiceQaGestureAction::Start { gesture_id },
                VoiceQaGestureAction::StopAndSubmit { gesture_id },
            ]
        );
        assert!(desktop.ports.dictation_edges().is_empty());

        finish_voice_qa(Some(gesture_id));
        assert!(!voice_qa_is_active());

        // Bare Fn press/release does nothing and passes through as Stock.
        desktop.reset_records();
        assert_eq!(
            keyboard_edge(KEY_FN, true, false, false),
            Disposition::Stock
        );
        assert_eq!(
            keyboard_edge(KEY_FN, false, false, false),
            Disposition::Stock
        );
        settle_async();
        assert!(desktop.voice_qa_actions().is_empty());
        assert!(desktop.ports.dictation_edges().is_empty());

        // Fn + companion key (A or auxiliary brightness) + Space must NOT trigger Voice Q&A.
        assert_eq!(
            keyboard_edge(KEY_FN, true, false, false),
            Disposition::Stock
        );
        assert_eq!(keyboard_edge(KEY_A, true, false, false), Disposition::Stock);
        assert_eq!(
            keyboard_edge(KEY_A, false, false, false),
            Disposition::Stock
        );
        assert_eq!(
            keyboard_edge(KEY_SPACE, true, false, false),
            Disposition::Stock
        );
        assert_eq!(
            keyboard_edge(KEY_SPACE, false, false, false),
            Disposition::Stock
        );
        assert_eq!(
            keyboard_edge(KEY_FN, false, false, false),
            Disposition::Stock
        );

        assert_eq!(
            keyboard_edge(KEY_FN, true, false, false),
            Disposition::Stock
        );
        abort_fn_companion();
        assert_eq!(
            keyboard_edge(KEY_SPACE, true, false, false),
            Disposition::Stock
        );
        assert_eq!(
            keyboard_edge(KEY_SPACE, false, false, false),
            Disposition::Stock
        );
        assert_eq!(
            keyboard_edge(KEY_FN, false, false, false),
            Disposition::Stock
        );
        settle_async();
        assert!(desktop.voice_qa_actions().is_empty());
    }

    // Verify RightOption ordinary dictation still works normally after Voice Q&A.
    reset_physical_state();
    finish_voice_qa(None);
    desktop.reset_records();
    assert_eq!(
        set_binding(&right_option_binding(), HotkeyMode::Hold),
        Availability::Available
    );
    assert_eq!(
        keyboard_edge(KEY_RIGHT_OPTION, true, false, false),
        Disposition::Pass
    );
    assert_eq!(
        keyboard_edge(KEY_RIGHT_OPTION, false, false, false),
        Disposition::Pass
    );
    let edges = wait_for_dictation_edges(&desktop, 2);
    assert!(matches!(
        edges[0],
        (DictationHotkeyEdge::Pressed { .. }, None)
    ));
    assert!(matches!(
        edges[1],
        (DictationHotkeyEdge::Released { .. }, None)
    ));
    assert!(desktop.voice_qa_actions().is_empty());

    // Verify Cmd+Shift+D ordinary dictation still works normally after Voice Q&A.
    reset_physical_state();
    finish_voice_qa(None);
    desktop.reset_records();
    assert_eq!(
        set_binding(&cmd_shift_d_binding(), HotkeyMode::Toggle),
        Availability::Available
    );
    assert_eq!(
        keyboard_edge(KEY_LEFT_CMD, true, false, false),
        Disposition::Stock
    );
    assert_eq!(
        keyboard_edge(KEY_LEFT_SHIFT, true, false, false),
        Disposition::Stock
    );
    assert_eq!(
        keyboard_edge(KEY_D, true, false, false),
        Disposition::Consume
    );
    assert_eq!(
        keyboard_edge(KEY_D, false, false, false),
        Disposition::Consume
    );
    assert_eq!(
        keyboard_edge(KEY_LEFT_SHIFT, false, false, false),
        Disposition::Stock
    );
    assert_eq!(
        keyboard_edge(KEY_LEFT_CMD, false, false, false),
        Disposition::Stock
    );
    let edges = wait_for_dictation_edges(&desktop, 2);
    assert!(matches!(
        edges[0],
        (DictationHotkeyEdge::Pressed { .. }, None)
    ));
    assert!(matches!(
        edges[1],
        (DictationHotkeyEdge::Released { .. }, None)
    ));
    assert!(desktop.voice_qa_actions().is_empty());
}

// 14. ConflictingSpace preserved, secure input rejected, and non-Fn Ask chord intact
#[test]
fn conflicting_space_secure_input_and_non_fn_ask_chord_preserved() {
    let (_guard, desktop) = acquire_harness();

    let space_binding = ShortcutBinding {
        primary: "Space".into(),
        modifiers: vec!["ctrl-left".into()],
    };
    assert_eq!(
        set_binding(&space_binding, HotkeyMode::Hold),
        Availability::ConflictingSpace
    );

    // Secure input blocks Voice Q&A.
    assert_eq!(
        set_binding(&fn_binding(), HotkeyMode::Auto),
        Availability::Available
    );
    SECURE_INPUT_ENABLED.store(true, Ordering::Release);
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, false, false),
        Disposition::Stock
    );
    assert_eq!(
        keyboard_edge(KEY_SPACE, false, false, false),
        Disposition::Stock
    );
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    settle_async();
    assert!(!voice_qa_is_active());
    assert!(desktop.voice_qa_actions().is_empty());
    SECURE_INPUT_ENABLED.store(false, Ordering::Release);

    // Existing non-Fn Ask chord (RightOption + Space) still opens legacy Ask without Voice Q&A.
    reset_physical_state();
    desktop.reset_records();
    assert_eq!(
        set_binding(&right_option_binding(), HotkeyMode::Hold),
        Availability::Available
    );
    assert_eq!(
        keyboard_edge(KEY_RIGHT_OPTION, true, false, false),
        Disposition::Pass
    );
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, false, false),
        Disposition::Consume
    );
    assert_eq!(
        keyboard_edge(KEY_SPACE, false, false, false),
        Disposition::Consume
    );
    assert_eq!(
        keyboard_edge(KEY_RIGHT_OPTION, false, false, false),
        Disposition::Pass
    );
    assert!(wait_until(Duration::from_millis(500), || {
        desktop.open_call_count() == 1
    }));
    assert!(!voice_qa_is_active());
    assert!(desktop.voice_qa_actions().is_empty());
}

// 15. Near-simultaneous Space-first buffering contract (can_buffer_space + replay on Fn↓)
#[test]
fn space_first_buffering_contract_works_for_fn_and_non_fn_bindings() {
    let (_guard, desktop) = acquire_harness();

    for (binding, expected_fn_down) in [
        (fn_binding(), Disposition::Pass),
        (right_option_binding(), Disposition::Stock),
        (cmd_shift_d_binding(), Disposition::Stock),
    ] {
        reset_physical_state();
        finish_voice_qa(None);
        desktop.reset_records();
        assert_eq!(
            set_binding(&binding, HotkeyMode::Auto),
            Availability::Available
        );

        // Space↓ arrives first: hotkey.rs checks can_buffer_space() and buffers Space↓.
        assert!(can_buffer_space());
        // Fn↓ arrives within SPACE_FIRST_GRACE (32ms): hotkey.rs calls ask_key_edge(Fn↓)
        // and then replays the buffered Space↓ into ask_key_edge(Space↓) regardless of
        // whether Fn↓ returned Pass or Stock.
        assert_eq!(keyboard_edge(KEY_FN, true, false, false), expected_fn_down);
        assert_eq!(
            keyboard_edge(KEY_SPACE, true, false, false),
            Disposition::Consume
        );
        assert!(voice_qa_is_active());
        assert!(!can_buffer_space());

        let gesture_id = match wait_for_voice_qa_count(&desktop, 1)[0] {
            VoiceQaGestureAction::Start { gesture_id } => gesture_id,
            other => panic!("expected Start, got {other:?}"),
        };
        assert_eq!(
            keyboard_edge(KEY_SPACE, false, false, false),
            Disposition::Consume
        );
        assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
        assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
        assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
        assert_eq!(
            wait_for_voice_qa_count(&desktop, 2),
            vec![
                VoiceQaGestureAction::Start { gesture_id },
                VoiceQaGestureAction::StopAndSubmit { gesture_id },
            ]
        );
        assert!(desktop.ports.dictation_edges().is_empty());
        finish_voice_qa(Some(gesture_id));
        assert!(!voice_qa_is_active());
    }
}

// 16. Enter confirms recording in Armed state and consumes Return pair cleanly
#[test]
fn enter_key_in_armed_stops_and_submits_and_consumes_pair() {
    let (_guard, desktop) = acquire_harness();
    const KEY_RETURN: u16 = 36;

    assert_eq!(
        set_binding(&fn_binding(), HotkeyMode::Auto),
        Availability::Available
    );
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, false, false),
        Disposition::Consume
    );
    let gesture_id = match wait_for_voice_qa_count(&desktop, 1)[0] {
        VoiceQaGestureAction::Start { gesture_id } => gesture_id,
        other => panic!("expected Start, got {other:?}"),
    };
    assert_eq!(
        keyboard_edge(KEY_SPACE, false, false, false),
        Disposition::Consume
    );
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);

    // Pressing Enter while Armed confirms & stops recording, consuming Enter↓/Enter↑.
    assert_eq!(
        keyboard_edge(KEY_RETURN, true, false, false),
        Disposition::Consume
    );
    assert_eq!(
        keyboard_edge(KEY_RETURN, true, true, false),
        Disposition::Consume
    );
    assert_eq!(
        keyboard_edge(KEY_RETURN, false, false, false),
        Disposition::Consume
    );
    assert_eq!(
        wait_for_voice_qa_count(&desktop, 2),
        vec![
            VoiceQaGestureAction::Start { gesture_id },
            VoiceQaGestureAction::StopAndSubmit { gesture_id },
        ]
    );
    assert!(desktop.ports.dictation_edges().is_empty());
    finish_voice_qa(Some(gesture_id));
    assert!(!voice_qa_is_active());
}

// 17. Open Voice Q&A window passes Enter for typing and dismisses cleanly on Fn without ordinary dictation
#[test]
fn fn_dismisses_open_voice_qa_window_without_ordinary_dictation_and_window_open_passes_enter() {
    let (_guard, desktop) = acquire_harness();
    const KEY_RETURN: u16 = 36;

    assert_eq!(
        set_binding(&fn_binding(), HotkeyMode::Auto),
        Availability::Available
    );
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_SPACE, true, false, false),
        Disposition::Consume
    );
    let gesture_id = match wait_for_voice_qa_count(&desktop, 1)[0] {
        VoiceQaGestureAction::Start { gesture_id } => gesture_id,
        other => panic!("expected Start, got {other:?}"),
    };
    assert_eq!(
        keyboard_edge(KEY_SPACE, false, false, false),
        Disposition::Consume
    );
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    assert_eq!(
        keyboard_edge(KEY_RETURN, true, false, false),
        Disposition::Consume
    );
    assert_eq!(
        keyboard_edge(KEY_RETURN, false, false, false),
        Disposition::Consume
    );
    assert_eq!(wait_for_voice_qa_count(&desktop, 2).len(), 2);

    // Host opens the Ask window -> hotkey enters WindowOpen.
    ask_window::hotkey::notify_voice_qa_window_open(gesture_id);
    assert!(voice_qa_is_active());

    // While WindowOpen, Enter passes through (Disposition::Stock) so typing in composer submits.
    assert_eq!(
        keyboard_edge(KEY_RETURN, true, false, false),
        Disposition::Stock
    );
    assert_eq!(
        keyboard_edge(KEY_RETURN, false, false, false),
        Disposition::Stock
    );

    // Pressing Fn while WindowOpen emits Dismiss and absorbs Fn↓/Fn↑ without starting dictation.
    assert_eq!(keyboard_edge(KEY_FN, true, false, false), Disposition::Pass);
    assert_eq!(keyboard_edge(KEY_FN, false, false, false), Disposition::Pass);
    assert_eq!(
        wait_for_voice_qa_count(&desktop, 3),
        vec![
            VoiceQaGestureAction::Start { gesture_id },
            VoiceQaGestureAction::StopAndSubmit { gesture_id },
            VoiceQaGestureAction::Dismiss { gesture_id },
        ]
    );
    assert!(!voice_qa_is_active());
    std::thread::sleep(Duration::from_millis(200));
    assert!(desktop.ports.dictation_edges().is_empty());
}
