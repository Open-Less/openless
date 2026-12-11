//! The production Ask keyboard controller runs against inert desktop effects.
//! Native::key_edge, pairing, physical modifiers and runtime routing are real.
use openless_core::DictationHotkeyEdge;
use std::{
    future::Future,
    pin::Pin,
    sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering},
    time::Duration,
};

#[path = "../../src/ask_window/hotkey.rs"]
pub(crate) mod hotkey;

static TEST_FOREGROUND_PID: AtomicU32 = AtomicU32::new(0);

pub fn set_test_foreground_pid(pid: Option<u32>) {
    TEST_FOREGROUND_PID.store(pid.unwrap_or(0), Ordering::Release);
}

pub fn active_space_epoch() -> u64 {
    0
}
pub fn foreground_pid() -> Option<u32> {
    let pid = TEST_FOREGROUND_PID.load(Ordering::Acquire);
    (pid != 0).then_some(pid)
}
pub fn install_test_runtime(desktop: &std::sync::Arc<Desktop>) {
    hotkey::install(std::sync::Arc::downgrade(desktop));
}

pub mod capture {
    pub struct Foreground {
        pub pid: u32,
    }
    pub struct Trigger;
    impl Trigger {
        pub fn at_key_event(_: Option<Foreground>) -> Self {
            Self
        }
    }
    pub fn foreground() -> Option<Foreground> {
        super::foreground_pid().map(|pid| Foreground { pid })
    }
}
pub mod voice {
    use super::*;
    #[derive(Clone)]
    pub struct Target;
    #[derive(Default)]
    pub struct Controller;
    impl Controller {
        pub fn manual(&self, _: Option<Target>, _: u64, _: bool, _: Option<hotkey::FnCommit>) {}
        pub fn release(&self, _: u64, _: Duration, _: bool, _: bool) {}
        pub fn cancel_press(&self, _: u64) {}
    }
}

pub struct Ports {
    ordinary_dictation_active: AtomicBool,
    dictation_edges: parking_lot::Mutex<Vec<(DictationHotkeyEdge, Option<hotkey::FnCommit>)>>,
}
impl Default for Ports {
    fn default() -> Self {
        Self {
            ordinary_dictation_active: AtomicBool::new(true),
            dictation_edges: parking_lot::Mutex::new(Vec::new()),
        }
    }
}
impl Ports {
    pub fn set_ordinary_dictation_active(&self, active: bool) {
        self.ordinary_dictation_active
            .store(active, Ordering::Release);
    }
    pub fn take_dictation_edges(&self) -> Vec<(DictationHotkeyEdge, Option<hotkey::FnCommit>)> {
        std::mem::take(&mut *self.dictation_edges.lock())
    }
    pub fn dictation_edges(&self) -> Vec<(DictationHotkeyEdge, Option<hotkey::FnCommit>)> {
        self.dictation_edges.lock().clone()
    }
    pub fn ordinary_dictation_is_active(&self) -> bool {
        self.ordinary_dictation_active.load(Ordering::Acquire)
    }
    pub fn ordinary_dictation_edge(
        &self,
        edge: DictationHotkeyEdge,
        fn_commit: Option<hotkey::FnCommit>,
    ) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        self.dictation_edges.lock().push((edge, fn_commit));
        Box::pin(async {})
    }
}
#[derive(Default)]
pub struct Desktop {
    pub ports: Ports,
    pub voice: voice::Controller,
    voice_qa_actions: parking_lot::Mutex<Vec<hotkey::VoiceQaGestureAction>>,
    open_calls: AtomicUsize,
}
impl Desktop {
    pub fn is_native_target(&self, _: Option<&capture::Foreground>) -> bool {
        false
    }
    pub fn target_at_press(&self) -> Option<voice::Target> {
        None
    }
    pub fn voice_is_pending(&self) -> bool {
        false
    }
    pub fn begin_open(&self) -> u64 {
        1
    }
    pub fn cancel_pending_open(&self) {}
    pub fn is_focused(&self) -> bool {
        false
    }
    pub fn warm_dictation(&self) {}
    pub fn dismiss_composer_from_escape(&self) {}
    pub(crate) fn on_voice_qa_gesture(&self, action: hotkey::VoiceQaGestureAction) {
        self.voice_qa_actions.lock().push(action);
    }
    pub(crate) fn voice_qa_is_active(&self) -> bool {
        hotkey::voice_qa_is_active()
    }
    pub fn take_voice_qa_actions(&self) -> Vec<hotkey::VoiceQaGestureAction> {
        std::mem::take(&mut *self.voice_qa_actions.lock())
    }
    pub fn voice_qa_actions(&self) -> Vec<hotkey::VoiceQaGestureAction> {
        self.voice_qa_actions.lock().clone()
    }
    pub fn open_call_count(&self) -> usize {
        self.open_calls.load(Ordering::Acquire)
    }
    pub fn reset_records(&self) {
        self.voice_qa_actions.lock().clear();
        self.ports.dictation_edges.lock().clear();
        self.open_calls.store(0, Ordering::Release);
    }
    pub async fn open_with(
        &self,
        _: Option<capture::Trigger>,
        _: Option<bool>,
        _: u64,
    ) -> Result<(), String> {
        self.open_calls.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }
}
