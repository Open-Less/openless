//! Hotkey supervisor and bridge loops for coordinator.

use super::*;
use crate::issue1266_debug::{
    Event as DebugEvent, Facts as DebugFacts, Kind as DebugKind, Operation as DebugOperation,
    Outcome as DebugOutcome, Probe as DebugProbe,
};

/// Dedicated consumer thread for immediate Esc cancellation.
pub(super) fn esc_cancel_bridge_loop(inner: Arc<Inner>, rx: mpsc::Receiver<()>) {
    esc_cancel_bridge_loop_with(inner, rx, |inner| {
        inner
            .host
            .block_on(super::dictation::cancel_active_session(inner));
    });
}

fn esc_cancel_bridge_loop_with(
    inner: Arc<Inner>,
    rx: mpsc::Receiver<()>,
    cancel: impl Fn(&Arc<Inner>),
) {
    while rx.recv().is_ok() {
        if inner.shortcut_recording_active.load(Ordering::SeqCst) {
            continue;
        }
        cancel(&inner);
    }
}

pub(super) fn combo_abort_bridge_loop(
    inner: Arc<Inner>,
    rx: mpsc::Receiver<crate::hotkey::HotkeyCombinedEdge>,
    handler: fn(&Arc<Inner>, crate::hotkey::HotkeyCombinedEdge),
) {
    while let Ok(edge) = rx.recv() {
        if inner.shortcut_recording_active.load(Ordering::SeqCst) {
            continue;
        }
        handler(&inner, edge);
    }
}

pub(super) fn spawn_esc_cancel_bridge(inner: &Arc<Inner>) -> mpsc::Sender<()> {
    let (cancel_tx, cancel_rx) = mpsc::channel::<()>();
    let bridge_inner = Arc::clone(inner);
    if let Err(e) = std::thread::Builder::new()
        .name("openless-esc-cancel-bridge".into())
        .spawn(move || esc_cancel_bridge_loop(bridge_inner, cancel_rx))
    {
        log::error!("[hotkey] esc-cancel-bridge 线程启动失败，Esc 取消将不可用: {e}");
    }
    cancel_tx
}

pub(super) fn spawn_combo_abort_bridge(
    inner: &Arc<Inner>,
    handler: fn(&Arc<Inner>, crate::hotkey::HotkeyCombinedEdge),
) -> mpsc::Sender<crate::hotkey::HotkeyCombinedEdge> {
    let (combo_tx, combo_rx) = mpsc::channel();
    let bridge_inner = Arc::clone(inner);
    std::thread::Builder::new()
        .name("openless-combo-abort-bridge".into())
        .spawn(move || combo_abort_bridge_loop(bridge_inner, combo_rx, handler))
        .ok();
    combo_tx
}

pub(super) fn hotkey_supervisor_loop(inner: Arc<Inner>) {
    let mut attempts: u32 = 0;
    let capability = HotkeyMonitor::capability();
    loop {
        if inner.shutdown.load(Ordering::SeqCst) {
            return;
        }
        let registration =
            crate::issue1266_debug::lock_host(&inner.settings_host_gate, DebugKind::MainHotkey);
        if inner.backend.ensure_runtime_ready().is_err() {
            drop(registration);
            std::thread::sleep(std::time::Duration::from_secs(1));
            continue;
        }

        let target = hotkey_runtime_target(&inner);

        if inner.hotkey.lock().is_some() {
            return;
        }
        *inner.hotkey_status.lock() = HotkeyStatus {
            adapter: capability.adapter,
            state: HotkeyStatusState::Starting,
            message: Some(format!("正在安装全局快捷键监听（第 {} 次）", attempts + 1)),
            last_error: None,
        };
        let trigger = crate::shortcut_binding::legacy_modifier_trigger(&target.dictation)
            .unwrap_or(crate::types::HotkeyTrigger::Custom);
        let binding = crate::types::HotkeyBinding {
            trigger,
            mode: target.dictation_mode,
            keys: None,
        };
        let (tx, rx) = mpsc::channel::<HotkeyEvent>();
        let cancel_tx = spawn_esc_cancel_bridge(&inner);
        let combo_tx = spawn_combo_abort_bridge(&inner, handle_trigger_combined);
        match HotkeyMonitor::start(binding, tx, cancel_tx, combo_tx) {
            Ok(monitor) => {
                let adapter = monitor.kind();
                *inner.hotkey.lock() = Some(monitor);
                if let Some(monitor) = inner.hotkey.lock().as_ref() {
                    let (qa_trigger, selection_polish_trigger, translation_trigger) =
                        modifier_shortcut_triggers(&inner);
                    monitor.update_modifier_shortcuts(
                        qa_trigger,
                        selection_polish_trigger,
                        translation_trigger,
                    );
                }
                *inner.hotkey_status.lock() = HotkeyStatus {
                    adapter,
                    state: HotkeyStatusState::Installed,
                    message: Some(format!("{} 已安装", adapter.display_name())),
                    last_error: None,
                };
                log::info!(
                    "[coord] hotkey listener installed (after {} attempt(s))",
                    attempts + 1
                );
                let inner_clone = Arc::clone(&inner);
                std::thread::Builder::new()
                    .name("openless-hotkey-bridge".into())
                    .spawn(move || hotkey_bridge_loop(inner_clone, rx))
                    .ok();
                return;
            }
            Err(e) => {
                attempts += 1;
                let error_message = e.message.clone();
                *inner.hotkey_status.lock() = HotkeyStatus {
                    adapter: capability.adapter,
                    state: HotkeyStatusState::Failed,
                    message: Some(error_message.clone()),
                    last_error: Some(e),
                };
                if attempts <= 3 || attempts % 10 == 0 {
                    log::warn!(
                        "[coord] hotkey listener attempt #{attempts} failed: {}; retrying in 3s",
                        error_message
                    );
                }
                drop(registration);
                std::thread::sleep(std::time::Duration::from_secs(3));
            }
        }
    }
}

pub(super) fn update_coding_agent_hotkey_binding_now(inner: &Arc<Inner>) -> Result<(), String> {
    take_coding_agent_hotkeys_on_main_thread(inner);
    Ok(())
}

pub(super) fn less_computer_modifier_bridge_loop(
    inner: Arc<Inner>,
    rx: mpsc::Receiver<HotkeyEvent>,
) {
    while let Ok(evt) = rx.recv() {
        if inner.shortcut_recording_active.load(Ordering::SeqCst) {
            continue;
        }
        let inner_cloned = Arc::clone(&inner);
        match evt {
            HotkeyEvent::Pressed { press_id, at } => {
                inner.host.block_on(async {
                    handle_less_computer_modifier_pressed(&inner_cloned, press_id, at).await
                });
            }
            HotkeyEvent::Released { press_id, at, .. } => {
                if inner.less_computer_press_generation.load(Ordering::SeqCst) != press_id {
                    continue;
                }
                let session_id = inner
                    .less_computer_voice
                    .lock()
                    .as_ref()
                    .map(LessComputerHostCapture::session_id);
                inner.host.block_on(async {
                    handle_less_computer_released(&inner_cloned, session_id, press_id, at).await
                });
            }
            HotkeyEvent::TranslationModifierPressed | HotkeyEvent::QaShortcutPressed => {}
        }
    }
}

async fn handle_less_computer_modifier_pressed(
    inner: &Arc<Inner>,
    press_id: u64,
    at: std::time::Instant,
) {
    inner
        .less_computer_press_generation
        .store(press_id, Ordering::SeqCst);
    if take_pending_less_combined(inner, press_id).is_some() {
        return;
    }
    let session_id = handle_less_computer_pressed(inner, press_id, at).await;
    if let Some(edge) = take_pending_less_combined(inner, press_id) {
        cancel_less_computer_voice_session(inner, press_id, edge.at, session_id);
    }
}

fn take_pending_less_combined(
    inner: &Arc<Inner>,
    press_id: u64,
) -> Option<crate::hotkey::HotkeyCombinedEdge> {
    let mut pending = inner.less_computer_combo_pending_press.lock();
    if pending
        .as_ref()
        .is_some_and(|edge| edge.press_id == press_id)
    {
        pending.take()
    } else {
        None
    }
}

fn cancel_less_computer_press(inner: &Arc<Inner>, edge: crate::hotkey::HotkeyCombinedEdge) {
    let press_id = edge.press_id;
    if press_id == 0 {
        return;
    }
    *inner.less_computer_combo_pending_press.lock() = Some(edge);
    if inner.less_computer_press_generation.load(Ordering::SeqCst) != press_id {
        return;
    }
    let session_id = inner
        .less_computer_voice
        .lock()
        .as_ref()
        .map(LessComputerHostCapture::session_id);
    cancel_less_computer_voice_session(inner, press_id, edge.at, session_id);
}

/// Tauri-side capture handle for the Core-owned Less Computer recording controller.
pub(super) enum LessComputerHostCapture {
    Starting(
        openless_core::SessionId,
        Arc<dyn openless_core::RecordingControlSink>,
    ),
    Recording(openless_core::LessComputerVoiceSession),
}

impl LessComputerHostCapture {
    fn session_id(&self) -> openless_core::SessionId {
        match self {
            Self::Starting(session_id, _) => *session_id,
            Self::Recording(session) => session.session_id(),
        }
    }

    async fn cancel(
        self,
        backend: &openless_core::OpenLessBackend,
    ) -> Result<(), openless_core::BackendError> {
        match self {
            Self::Starting(session_id, _) => backend.cancel_less_computer(Some(session_id)).await,
            Self::Recording(session) => session.cancel().await,
        }
    }
}

fn take_less_computer_host_capture(
    slot: &Mutex<Option<LessComputerHostCapture>>,
    expected_session_id: Option<openless_core::SessionId>,
) -> Option<LessComputerHostCapture> {
    let mut slot = slot.lock();
    if expected_session_id.is_some_and(|expected| {
        slot.as_ref().map(LessComputerHostCapture::session_id) != Some(expected)
    }) {
        return None;
    }
    slot.take()
}

fn attach_less_computer_recording(
    slot: &Mutex<Option<LessComputerHostCapture>>,
    session: openless_core::LessComputerVoiceSession,
) -> Result<(), openless_core::LessComputerVoiceSession> {
    let mut slot = slot.lock();
    if !matches!(slot.as_ref(), Some(LessComputerHostCapture::Starting(id, _)) if *id == session.session_id())
    {
        return Err(session);
    }
    *slot = Some(LessComputerHostCapture::Recording(session));
    Ok(())
}

struct LessComputerRecordingControl {
    inner: std::sync::Weak<Inner>,
    pending: Mutex<
        Vec<(
            openless_core::SessionId,
            openless_core::RecordingControlAction,
        )>,
    >,
}

impl LessComputerRecordingControl {
    fn new(inner: &Arc<Inner>) -> Self {
        Self {
            inner: Arc::downgrade(inner),
            pending: Mutex::new(Vec::new()),
        }
    }

    fn apply(
        inner: &Arc<Inner>,
        session_id: openless_core::SessionId,
        action: openless_core::RecordingControlAction,
    ) {
        match action {
            openless_core::RecordingControlAction::Stop => {
                let task_inner = Arc::clone(inner);
                inner.host.spawn(async move {
                    let _ = finish_less_computer_voice_session(&task_inner, Some(session_id)).await;
                });
            }
            openless_core::RecordingControlAction::Cancel => {
                cancel_less_computer_capture(inner, Some(session_id));
            }
        }
    }

    fn flush(&self, session_id: openless_core::SessionId) {
        let requests = {
            let mut pending = self.pending.lock();
            let mut requests = Vec::new();
            let mut index = 0;
            while index < pending.len() {
                if pending[index].0 == session_id {
                    requests.push(pending.remove(index));
                } else {
                    index += 1;
                }
            }
            requests
        };
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        for (_, action) in requests {
            Self::apply(&inner, session_id, action);
        }
    }
}

impl openless_core::RecordingControlSink for LessComputerRecordingControl {
    fn request(
        &self,
        session_id: openless_core::SessionId,
        action: openless_core::RecordingControlAction,
    ) -> Result<(), openless_core::BackendError> {
        let inner = self.inner.upgrade().ok_or_else(|| {
            openless_core::BackendError::new(
                openless_core::BackendErrorCode::Cancelled,
                "Less Computer host session is no longer available",
            )
        })?;
        let mut pending = self.pending.lock();
        let ready = inner
            .less_computer_voice
            .lock()
            .as_ref()
            .is_some_and(|capture| matches!(capture,
                LessComputerHostCapture::Recording(session) if session.session_id() == session_id
            ));
        if ready {
            drop(pending);
            Self::apply(&inner, session_id, action);
        } else {
            pending.push((session_id, action));
        }
        Ok(())
    }
}

fn take_less_computer_capture(
    inner: &Arc<Inner>,
    expected_session_id: Option<openless_core::SessionId>,
) -> Option<openless_core::LessComputerVoiceSession> {
    let mut slot = inner.less_computer_voice.lock();
    if let Some(expected_session_id) = expected_session_id {
        if slot.as_ref().map(|session| session.session_id()) != Some(expected_session_id) {
            return None;
        }
    }
    if !matches!(slot.as_ref(), Some(LessComputerHostCapture::Recording(_))) {
        return None;
    }
    match slot.take() {
        Some(LessComputerHostCapture::Recording(session)) => Some(session),
        _ => unreachable!("recording capture checked under the same lock"),
    }
}

pub(super) fn cancel_less_computer_capture(
    inner: &Arc<Inner>,
    expected_session_id: Option<openless_core::SessionId>,
) {
    let session = take_less_computer_host_capture(&inner.less_computer_voice, expected_session_id);
    if session.is_none() && expected_session_id.is_some() {
        return;
    }
    inner
        .less_computer_press_generation
        .store(0, Ordering::SeqCst);
    let spawner = inner.host.clone();
    let host = inner.host.clone();
    let backend = Arc::clone(&inner.backend);
    spawner.spawn(async move {
        if let Some(session) = session {
            if let Err(error) = session.cancel(&backend).await {
                log::warn!("[less-computer] cancel failed: {error}");
            }
        }
        if backend.less_computer_active_session().is_none() {
        }
    });
}

pub(super) async fn cancel_active_less_computer(
    inner: &Arc<Inner>,
) -> Result<bool, openless_core::BackendError> {
    let capture = take_less_computer_host_capture(&inner.less_computer_voice, None);
    let session_id = capture
        .as_ref()
        .map(LessComputerHostCapture::session_id)
        .or_else(|| inner.backend.less_computer_active_session());
    let Some(session_id) = session_id else {
        return Ok(false);
    };
    inner
        .less_computer_press_generation
        .store(0, Ordering::SeqCst);
    inner.less_computer_combo_pending_press.lock().take();
    let result = match capture {
        Some(capture) => capture.cancel(&inner.backend).await,
        None => inner.backend.cancel_less_computer(Some(session_id)).await,
    };
    if inner.backend.less_computer_active_session().is_none() {
    }
    result.map(|()| true)
}

fn cancel_less_computer_voice_session(
    inner: &Arc<Inner>,
    press_id: u64,
    at: std::time::Instant,
    session_id: Option<openless_core::SessionId>,
) {
    let Some(session_id) = session_id else { return };
    if inner.less_computer_press_generation.load(Ordering::SeqCst) != press_id {
        return;
    }
    let _ = inner.backend.dispatch_less_computer_hotkey_edge(
        openless_core::DictationHotkeyEdge::Combined { press_id, at },
    );
    log::info!("[less-computer] 触发键与其他键组合按下 —— 取消本次按下开出的会话");
    cancel_less_computer_capture(inner, Some(session_id));
}

pub(super) async fn finish_less_computer_voice_session(
    inner: &Arc<Inner>,
    expected_session_id: Option<openless_core::SessionId>,
) -> Result<bool, openless_core::BackendError> {
    let session = take_less_computer_capture(inner, expected_session_id);
    let Some(session) = session else {
        return Ok(false);
    };
    let result = session.finish().await;
    if let Err(error) = &result {
        log::warn!("[less-computer] finish failed: {error}");
    }
    if inner.backend.less_computer_active_session().is_none() {
    }
    result.map(|_| true)
}

pub(super) fn less_computer_combo_bridge_loop(
    inner: Arc<Inner>,
    rx: mpsc::Receiver<ComboHotkeyEvent>,
) {
    let mut owned_session = None;
    while let Ok(evt) = rx.recv() {
        if inner.shortcut_recording_active.load(Ordering::SeqCst) {
            continue;
        }
        let inner_cloned = Arc::clone(&inner);
        match evt {
            ComboHotkeyEvent::Pressed { at } => {
                let press_id = crate::hotkey::next_press_id();
                owned_session = inner
                    .host
                    .block_on(async {
                        handle_less_computer_pressed(&inner_cloned, press_id, at).await
                    })
                    .map(|session_id| (session_id, press_id));
            }
            ComboHotkeyEvent::Released { at } => {
                let Some((session_id, press_id)) = owned_session.take() else {
                    continue;
                };
                inner.host.block_on(async {
                    handle_less_computer_released(&inner_cloned, Some(session_id), press_id, at)
                        .await
                });
            }
        }
    }
}

pub(super) async fn handle_less_computer_pressed(
    inner: &Arc<Inner>,
    press_id: u64,
    at: std::time::Instant,
) -> Option<openless_core::SessionId> {
    if !hotkey_runtime_target(inner).coding_agent_enabled {
        return None;
    }
    inner
        .less_computer_press_generation
        .store(press_id, Ordering::SeqCst);
    let action = inner.backend.dispatch_less_computer_hotkey_edge(
        openless_core::DictationHotkeyEdge::Pressed { press_id, at },
    );
    if matches!(action, openless_core::LessComputerHotkeyAction::Noop) {
        return None;
    }
    if !matches!(action, openless_core::LessComputerHotkeyAction::Start) {
        if matches!(action, openless_core::LessComputerHotkeyAction::Finish) {
            let _ = finish_less_computer_voice_session(inner, None).await;
        } else if matches!(action, openless_core::LessComputerHotkeyAction::Cancel) {
            let session_id = inner
                .less_computer_voice
                .lock()
                .as_ref()
                .map(LessComputerHostCapture::session_id);
            cancel_less_computer_voice_session(inner, press_id, at, session_id);
        }
        return None;
    }
    start_less_computer_capture(inner, openless_core::LessComputerVoiceOptions::default())
        .await
        .ok()
}

pub(super) async fn start_less_computer_capture(
    inner: &Arc<Inner>,
    options: openless_core::LessComputerVoiceOptions,
) -> Result<openless_core::SessionId, openless_core::BackendError> {
    let session_id = openless_core::SessionId::new();
    let recording_control = Arc::new(LessComputerRecordingControl::new(inner));
    {
        let mut slot = inner.less_computer_voice.lock();
        if slot.is_some() {
            return Err(openless_core::BackendError::new(
                openless_core::BackendErrorCode::Busy,
                "Less Computer voice input is already active",
            ));
        }
        *slot = Some(LessComputerHostCapture::Starting(
            session_id,
            recording_control.clone(),
        ));
    }
    match inner
        .backend
        .start_less_computer_voice_with(
            session_id,
            Arc::clone(&recording_control) as Arc<dyn openless_core::RecordingControlSink>,
            options,
        )
        .await
    {
        Ok(session) => {
            if let Err(session) =
                attach_less_computer_recording(&inner.less_computer_voice, session)
            {
                let _ = session.cancel().await;
                return Err(openless_core::BackendError::new(
                    openless_core::BackendErrorCode::Cancelled,
                    "Less Computer voice session was cancelled while starting",
                ));
            }
            recording_control.flush(session_id);
            log::info!(
                "[less-computer] voice session started (session={session_id}, mode={:?})",
                options.mode
            );
            Ok(session_id)
        }
        Err(error) => {
            let mut slot = inner.less_computer_voice.lock();
            if matches!(slot.as_ref(), Some(LessComputerHostCapture::Starting(id, _)) if *id == session_id)
            {
                slot.take();
            }
            log::warn!("[less-computer] voice session startup failed: {error}");
            Err(error)
        }
    }
}

pub(super) async fn cancel_less_computer_voice_request(
    inner: &Arc<Inner>,
    session_id: openless_core::SessionId,
) -> Result<bool, openless_core::BackendError> {
    let owns_capture = inner
        .less_computer_voice
        .lock()
        .as_ref()
        .map(LessComputerHostCapture::session_id)
        == Some(session_id);
    if owns_capture {
        cancel_less_computer_capture(inner, Some(session_id));
        return Ok(true);
    }
    if inner.backend.less_computer_capture_cancelled(session_id) {
        return Ok(false);
    }
    inner
        .backend
        .cancel_less_computer(Some(session_id))
        .await
        .map(|()| true)
}

pub(super) fn request_less_computer_voice_stop(
    inner: &Arc<Inner>,
    session_id: openless_core::SessionId,
) -> Result<bool, openless_core::BackendError> {
    request_less_computer_voice_stop_with(inner, session_id, |task| {
        inner.host.spawn(task);
    })
}

fn request_less_computer_voice_stop_with(
    inner: &Arc<Inner>,
    session_id: openless_core::SessionId,
    spawn: impl FnOnce(futures_util::future::BoxFuture<'static, ()>),
) -> Result<bool, openless_core::BackendError> {
    let starting = match inner.less_computer_voice.lock().as_ref() {
        Some(LessComputerHostCapture::Starting(id, control)) if *id == session_id => {
            Some(control.clone())
        }
        Some(LessComputerHostCapture::Recording(session)) if session.session_id() == session_id => {
            None
        }
        _ => return Ok(false),
    };
    if let Some(control) = starting {
        return control
            .request(session_id, openless_core::RecordingControlAction::Stop)
            .map(|()| true);
    }
    let task_inner = Arc::clone(inner);
    spawn(Box::pin(async move {
        let _ = finish_less_computer_voice_session(&task_inner, Some(session_id)).await;
    }));
    Ok(true)
}

pub(super) async fn handle_less_computer_released(
    inner: &Arc<Inner>,
    expected_session_id: Option<openless_core::SessionId>,
    press_id: u64,
    at: std::time::Instant,
) {
    let Some(session_id) = expected_session_id else {
        return;
    };
    if inner.less_computer_press_generation.load(Ordering::SeqCst) != press_id
        || inner
            .less_computer_voice
            .lock()
            .as_ref()
            .map(LessComputerHostCapture::session_id)
            != Some(session_id)
    {
        return;
    }
    let action = inner.backend.dispatch_less_computer_hotkey_edge(
        openless_core::DictationHotkeyEdge::Released { press_id, at },
    );
    if !matches!(action, openless_core::LessComputerHotkeyAction::Finish) {
        return;
    }
    let _ = finish_less_computer_voice_session(inner, Some(session_id)).await;
}

pub(super) fn take_coding_agent_hotkeys_on_main_thread(inner: &Arc<Inner>) {
    inner.coding_agent_modifier_hotkey.lock().take();
    take_coding_agent_combo_hotkey_on_main_thread(inner);
}

pub(super) fn take_coding_agent_combo_hotkey_on_main_thread(inner: &Arc<Inner>) {
    let main_inner = Arc::clone(inner);
    if inner
        .host
        .run_on_main_thread(move || {
            main_inner.coding_agent_combo_hotkey.lock().take();
        })
        .is_err()
    {
        inner.coding_agent_combo_hotkey.lock().take();
    }
}

pub(super) fn combo_hotkey_supervisor_loop(inner: Arc<Inner>) {
    let mut attempts: u32 = 0;
    loop {
        if inner.shutdown.load(Ordering::SeqCst) {
            return;
        }
        let registration =
            crate::issue1266_debug::lock_host(&inner.settings_host_gate, DebugKind::ComboHotkey);
        if inner.backend.ensure_runtime_ready().is_err() {
            drop(registration);
            std::thread::sleep(std::time::Duration::from_secs(1));
            continue;
        }

        let target = hotkey_runtime_target(&inner);
        if crate::shortcut_binding::legacy_modifier_trigger(&target.dictation).is_some() {
            take_combo_hotkey_on_main_thread(&inner);
            inner.side_aware_combo.lock().take();
            inner.mouse_dictation.lock().take();
            return;
        }

        let binding = target.dictation;
        if is_unconfigured_shortcut(&binding) {
            take_combo_hotkey_on_main_thread(&inner);
            inner.side_aware_combo.lock().take();
            inner.mouse_dictation.lock().take();
            return;
        }

        let coordinator = Coordinator {
            inner: Arc::clone(&inner),
        };
        match coordinator.try_update_native_dictation_binding() {
            Ok(()) => return,
            Err(error) => {
                attempts += 1;
                if attempts <= 3 || attempts % 10 == 0 {
                    log::warn!("[coord] dictation shortcut registration attempt {attempts} failed: {error}; retrying in 3s");
                }
                drop(registration);
                std::thread::sleep(std::time::Duration::from_secs(3));
            }
        }
    }
}

pub(super) fn combo_hotkey_bridge_loop(inner: Arc<Inner>, rx: mpsc::Receiver<ComboHotkeyEvent>) {
    let mut current_press_id = 0;
    while let Ok(evt) = rx.recv() {
        if inner.shortcut_recording_active.load(Ordering::SeqCst) {
            continue;
        }
        let inner_cloned = Arc::clone(&inner);
        match evt {
            ComboHotkeyEvent::Pressed { at } => {
                current_press_id = crate::hotkey::next_press_id();
                if matches!(
                    hotkey_runtime_target(&inner_cloned).dictation_mode,
                    crate::types::HotkeyMode::Hold
                ) && !(inner_cloned.backend.get_preferences().voice_activation_enabled
                    && inner_cloned.backend.get_preferences().voice_activation_hotkey_linked)
                {
                    let press_id = current_press_id;
                    let task_inner = Arc::clone(&inner_cloned);
                    let _ = inner_cloned.host.spawn(async move {
                        handle_pressed_edge(&task_inner, at, press_id).await;
                    });
                } else {
                    inner.host.block_on(async {
                        handle_pressed_edge(&inner_cloned, at, current_press_id).await;
                    });
                }
            }
            ComboHotkeyEvent::Released { at } => {
                let press_id = std::mem::take(&mut current_press_id);
                if matches!(
                    hotkey_runtime_target(&inner_cloned).dictation_mode,
                    crate::types::HotkeyMode::Hold
                ) && !(inner_cloned.backend.get_preferences().voice_activation_enabled
                    && inner_cloned.backend.get_preferences().voice_activation_hotkey_linked)
                {
                    let task_inner = Arc::clone(&inner_cloned);
                    let _ = inner_cloned.host.spawn(async move {
                        handle_released_edge(&task_inner, at, press_id).await;
                    });
                } else {
                    inner.host.block_on(async {
                        handle_released_edge(&inner_cloned, at, press_id).await;
                    });
                }
            }
        }
    }
}

pub(super) fn translation_hotkey_supervisor_loop(inner: Arc<Inner>) {
    let mut attempts: u32 = 0;
    loop {
        if inner.shutdown.load(Ordering::SeqCst) {
            return;
        }
        let registration = crate::issue1266_debug::lock_host(
            &inner.settings_host_gate,
            DebugKind::TranslationHotkey,
        );
        if inner.backend.ensure_runtime_ready().is_err() {
            drop(registration);
            std::thread::sleep(std::time::Duration::from_secs(1));
            continue;
        }

        let binding = hotkey_runtime_target(&inner).translation;
        if is_unconfigured_shortcut(&binding)
            || is_builtin_translation_shift(&binding)
            || crate::shortcut_binding::legacy_modifier_trigger(&binding).is_some()
        {
            take_translation_hotkey_on_main_thread(&inner);
            if let Some(monitor) = inner.hotkey.lock().as_ref() {
                let (qa_trigger, selection_polish_trigger, translation_trigger) =
                    modifier_shortcut_triggers(&inner);
                monitor.update_modifier_shortcuts(
                    qa_trigger,
                    selection_polish_trigger,
                    translation_trigger,
                );
            }
            return;
        }

        if inner.translation_hotkey.lock().is_some() {
            return;
        }

        let (tx, rx) = mpsc::channel::<ComboHotkeyEvent>();
        let (init_tx, init_rx) =
            mpsc::sync_channel::<Result<ComboHotkeyMonitor, ComboHotkeyError>>(0);
        let binding_for_main = binding.clone();
        if inner
            .host
            .run_on_main_thread(move || {
                let result = ComboHotkeyMonitor::start(binding_for_main, tx);
                let _ = init_tx.send(result);
            })
            .is_err()
        {
            drop(registration);
            std::thread::sleep(std::time::Duration::from_secs(1));
            continue;
        }

        let init_result = match init_rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(r) => r,
            Err(_) => {
                drop(init_rx);
                attempts += 1;
                drop(registration);
                std::thread::sleep(std::time::Duration::from_secs(3));
                continue;
            }
        };

        match init_result {
            Ok(monitor) => {
                *inner.translation_hotkey.lock() = Some(monitor);
                let inner_clone = Arc::clone(&inner);
                std::thread::Builder::new()
                    .name("openless-translation-hotkey-bridge".into())
                    .spawn(move || translation_hotkey_bridge_loop(inner_clone, rx))
                    .ok();
                attempts = 0;
            }
            Err(e) => {
                attempts += 1;
                if attempts <= 3 || attempts % 10 == 0 {
                    log::warn!(
                        "[coord] translation hotkey 第 {attempts} 次注册失败: {e}; 3s 后重试"
                    );
                }
                drop(registration);
                std::thread::sleep(std::time::Duration::from_secs(3));
            }
        }
    }
}

pub(super) fn update_translation_hotkey_on_main_thread(
    inner: Arc<Inner>,
    binding: crate::types::ShortcutBinding,
) -> Result<(), ComboHotkeyError> {
    if let Some(monitor) = inner.translation_hotkey.lock().as_ref() {
        return monitor.update_binding(binding);
    }
    let (tx, rx) = mpsc::channel::<ComboHotkeyEvent>();
    let monitor = ComboHotkeyMonitor::start(binding, tx)?;
    *inner.translation_hotkey.lock() = Some(monitor);
    let bridge_inner = Arc::clone(&inner);
    std::thread::Builder::new()
        .name("openless-translation-hotkey-bridge".into())
        .spawn(move || translation_hotkey_bridge_loop(bridge_inner, rx))
        .map_err(|e| ComboHotkeyError::RegisterFailed(format!("spawn bridge thread: {e}")))?;
    Ok(())
}

pub(super) fn translation_hotkey_bridge_loop(
    inner: Arc<Inner>,
    rx: mpsc::Receiver<ComboHotkeyEvent>,
) {
    while let Ok(evt) = rx.recv() {
        if inner.shortcut_recording_active.load(Ordering::SeqCst) {
            continue;
        }
        if matches!(evt, ComboHotkeyEvent::Pressed { .. }) {
            inner.host.block_on(async {
                arm_translation_if_effective(&inner).await;
            });
        }
    }
}

pub(super) fn action_hotkey_supervisor_loop(inner: Arc<Inner>, kind: ActionHotkeyKind) {
    let mut attempts: u32 = 0;
    loop {
        if inner.shutdown.load(Ordering::SeqCst) {
            return;
        }
        let registration =
            crate::issue1266_debug::lock_host(&inner.settings_host_gate, DebugKind::ActionHotkey);
        if inner.backend.ensure_runtime_ready().is_err() {
            drop(registration);
            std::thread::sleep(std::time::Duration::from_secs(1));
            continue;
        }

        let Some(binding) = action_hotkey_binding(&inner, kind) else {
            take_action_hotkey_on_main_thread(&inner, kind);
            return;
        };
        if is_modifier_only_shortcut(&binding) {
            take_action_hotkey_on_main_thread(&inner, kind);
            return;
        }

        if action_hotkey_slot(&inner, kind).lock().is_some() {
            return;
        }

        let (tx, rx) = mpsc::channel::<ComboHotkeyEvent>();
        let (init_tx, init_rx) =
            mpsc::sync_channel::<Result<ComboHotkeyMonitor, ComboHotkeyError>>(0);
        let binding_for_main = binding.clone();
        let debug_registration = DebugOperation::new(DebugProbe::P2);
        debug_registration.mark(DebugEvent::Requested);
        if inner
            .host
            .run_on_main_thread(move || {
                debug_registration.mark(DebugEvent::Entered);
                let result = ComboHotkeyMonitor::start(binding_for_main, tx);
                debug_registration.record(
                    DebugEvent::Returned,
                    if result.is_ok() {
                        DebugOutcome::Ok
                    } else {
                        DebugOutcome::Error
                    },
                    DebugFacts::default(),
                );
                let _ = init_tx.send(result);
            })
            .is_err()
        {
            drop(registration);
            std::thread::sleep(std::time::Duration::from_secs(1));
            continue;
        }

        debug_registration.mark(DebugEvent::AckWait);
        let init_result = match init_rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(r) => {
                debug_registration.mark(DebugEvent::AckReceived);
                r
            }
            Err(_) => {
                debug_registration.mark(DebugEvent::AckTimedOut);
                drop(init_rx);
                attempts += 1;
                if attempts <= 3 || attempts % 10 == 0 {
                    log::warn!(
                        "[coord] action hotkey {kind:?} 第 {attempts} 次注册超时；3s 后重试"
                    );
                }
                drop(registration);
                std::thread::sleep(std::time::Duration::from_secs(3));
                continue;
            }
        };

        match init_result {
            Ok(monitor) => {
                *action_hotkey_slot(&inner, kind).lock() = Some(monitor);
                log::info!(
                    "[coord] action hotkey {kind:?} listener installed after {} attempt(s)",
                    attempts + 1
                );
                let inner_clone = Arc::clone(&inner);
                std::thread::Builder::new()
                    .name(action_hotkey_bridge_thread_name(kind).into())
                    .spawn(move || action_hotkey_bridge_loop(inner_clone, rx, kind))
                    .ok();
                attempts = 0;
            }
            Err(e) => {
                attempts += 1;
                if attempts <= 3 || attempts % 10 == 0 {
                    log::warn!(
                        "[coord] action hotkey {kind:?} 第 {attempts} 次注册失败: {e}; 3s 后重试"
                    );
                }
                drop(registration);
                std::thread::sleep(std::time::Duration::from_secs(3));
            }
        }
    }
}

pub(super) fn action_hotkey_bridge_loop(
    inner: Arc<Inner>,
    rx: mpsc::Receiver<ComboHotkeyEvent>,
    kind: ActionHotkeyKind,
) {
    while let Ok(evt) = rx.recv() {
        if inner.shortcut_recording_active.load(Ordering::SeqCst) {
            continue;
        }
        if matches!(evt, ComboHotkeyEvent::Pressed { .. }) {
            handle_action_hotkey_pressed(&inner, kind);
        }
    }
}

pub(super) fn handle_action_hotkey_pressed(inner: &Arc<Inner>, kind: ActionHotkeyKind) {
    match kind {
        ActionHotkeyKind::SwitchStyle => switch_to_previous_style(inner),
        ActionHotkeyKind::OpenApp => inner.host.show_main_window(),
        ActionHotkeyKind::QuickNote => {
            let backend = Arc::clone(&inner.backend);
            inner.host.spawn(async move {
                let phase = backend.snapshot().dictation.phase;
                let result = match phase {
                    openless_core::DictationPhase::Idle => backend
                        .start_dictation_with_options(openless_core::DictationStartOptions {
                            insert_text: false,
                            output_target: openless_core::DictationOutputTarget::QuickNote,
                            ..openless_core::DictationStartOptions::default()
                        })
                        .await
                        .map(|_| ()),
                    openless_core::DictationPhase::Starting
                    | openless_core::DictationPhase::Recording
                        if matches!(
                            backend.dictation_output_target(),
                            Some(
                                openless_core::DictationOutputTarget::QuickNote
                                    | openless_core::DictationOutputTarget::Undecided
                            )
                        ) =>
                    {
                        backend
                            .stop_dictation_with_options(openless_core::DictationStopOptions {
                                quick_note: Some(true),
                                ..openless_core::DictationStopOptions::default()
                            })
                            .await
                            .map(|_| ())
                    }
                    _ => Ok(()),
                };
                if let Err(error) = result {
                    log::warn!("[coord] quick note hotkey failed: {error}");
                }
            });
        }
    }
}

pub(super) fn switch_to_previous_style(inner: &Arc<Inner>) {
    let selected = match inner.backend.activate_previous_style_pack() {
        Ok(selected) => selected,
        Err(error) => {
            log::warn!("[coord] switch style hotkey failed: {error}");
            return;
        }
    };
    let Some(selected) = selected else {
        log::info!("[coord] switch style hotkey ignored: enabled style count <= 1");
        return;
    };
    log::info!(
        "[coord] switch style hotkey changed active style pack to {}",
        selected.id
    );
}

pub(super) fn take_combo_hotkey_on_main_thread(inner: &Arc<Inner>) {
    let main_inner = Arc::clone(inner);
    if inner
        .host
        .run_on_main_thread(move || {
            main_inner.combo_hotkey.lock().take();
        })
        .is_err()
    {
        inner.combo_hotkey.lock().take();
    }
}

pub(super) fn take_translation_hotkey_on_main_thread(inner: &Arc<Inner>) {
    let main_inner = Arc::clone(inner);
    if inner
        .host
        .run_on_main_thread(move || {
            main_inner.translation_hotkey.lock().take();
        })
        .is_err()
    {
        inner.translation_hotkey.lock().take();
    }
}

pub(super) fn take_action_hotkey_on_main_thread(inner: &Arc<Inner>, kind: ActionHotkeyKind) {
    let main_inner = Arc::clone(inner);
    if inner
        .host
        .run_on_main_thread(move || {
            action_hotkey_slot(&main_inner, kind).lock().take();
        })
        .is_err()
    {
        action_hotkey_slot(inner, kind).lock().take();
    }
}

pub(super) fn action_hotkey_slot(
    inner: &Arc<Inner>,
    kind: ActionHotkeyKind,
) -> &Mutex<Option<ComboHotkeyMonitor>> {
    match kind {
        ActionHotkeyKind::SwitchStyle => &inner.switch_style_hotkey,
        ActionHotkeyKind::OpenApp => &inner.open_app_hotkey,
        ActionHotkeyKind::QuickNote => &inner.quick_note_hotkey,
    }
}

pub(super) fn action_hotkey_binding(
    inner: &Arc<Inner>,
    kind: ActionHotkeyKind,
) -> Option<crate::types::ShortcutBinding> {
    let target = hotkey_runtime_target(inner);
    match kind {
        ActionHotkeyKind::SwitchStyle => target.switch_style,
        ActionHotkeyKind::OpenApp => target.open_app,
        ActionHotkeyKind::QuickNote => target.quick_note,
    }
}

pub(super) fn hotkey_runtime_target(inner: &Arc<Inner>) -> openless_core::HotkeyRuntimeTarget {
    let mut target = inner.hotkey_runtime_target.lock().clone();
    target.coding_agent_enabled = false;
    target.coding_agent_voice = None;
    target
}

pub(super) fn is_modifier_only_shortcut(binding: &crate::types::ShortcutBinding) -> bool {
    binding.modifiers.is_empty()
        && (binding.primary.eq_ignore_ascii_case("shift")
            || crate::shortcut_binding::legacy_modifier_trigger(binding).is_some())
}

pub(super) fn is_unconfigured_shortcut(binding: &crate::types::ShortcutBinding) -> bool {
    binding.primary.trim().is_empty()
}

pub(super) fn action_hotkey_bridge_thread_name(kind: ActionHotkeyKind) -> &'static str {
    match kind {
        ActionHotkeyKind::SwitchStyle => "openless-switch-style-hotkey-bridge",
        ActionHotkeyKind::OpenApp => "openless-open-app-hotkey-bridge",
        ActionHotkeyKind::QuickNote => "openless-quick-note-hotkey-bridge",
    }
}

fn replace_style_pack_hotkey_registrations<R>(
    entries: &[crate::types::StylePackHotkey],
    registrations: &mut std::collections::HashMap<String, R>,
    mut register: impl FnMut(&crate::types::StylePackHotkey) -> Result<R, String>,
) -> Result<(), String> {
    registrations.clear();
    for entry in entries {
        match register(entry) {
            Ok(registration) => {
                registrations.insert(entry.pack_id.clone(), registration);
            }
            Err(error) => {
                registrations.clear();
                return Err(error);
            }
        }
    }
    Ok(())
}

fn style_pack_hotkey_registrations_match<R>(
    desired: &[crate::types::StylePackHotkey],
    registrations: &std::collections::HashMap<String, R>,
    binding_of: impl for<'a> Fn(&'a R) -> &'a crate::types::ShortcutBinding,
) -> bool {
    desired.len() == registrations.len()
        && desired.iter().all(|entry| {
            registrations
                .get(&entry.pack_id)
                .is_some_and(|registration| binding_of(registration) == &entry.binding)
        })
}

fn configured_style_pack_hotkeys(inner: &Arc<Inner>) -> Vec<crate::types::StylePackHotkey> {
    hotkey_runtime_target(inner)
        .style_packs
        .into_iter()
        .filter(|entry| {
            !is_unconfigured_shortcut(&entry.binding) && !is_modifier_only_shortcut(&entry.binding)
        })
        .collect()
}

pub(super) fn style_pack_hotkey_supervisor_loop(inner: Arc<Inner>) {
    let mut attempts: u32 = 0;
    loop {
        if inner.shutdown.load(Ordering::SeqCst) {
            return;
        }
        let registration =
            crate::issue1266_debug::lock_host(&inner.settings_host_gate, DebugKind::StyleHotkey);
        if inner.backend.ensure_runtime_ready().is_err() {
            drop(registration);
            std::thread::sleep(std::time::Duration::from_secs(1));
            continue;
        }

        let desired = configured_style_pack_hotkeys(&inner);
        let registrations_match = {
            let registrations = inner.style_pack_hotkeys.lock();
            style_pack_hotkey_registrations_match(&desired, &registrations, |registration| {
                &registration.binding
            })
        };
        if registrations_match {
            attempts = 0;
            drop(registration);
            std::thread::sleep(std::time::Duration::from_secs(5));
            continue;
        }

        match try_sync_style_pack_hotkeys_on_main_thread(&inner) {
            Ok(()) => {
                log::info!(
                    "[coord] style pack hotkey listeners synchronized after {} attempt(s)",
                    attempts + 1
                );
                attempts = 0;
                drop(registration);
                std::thread::sleep(std::time::Duration::from_secs(5));
            }
            Err(error) => {
                attempts += 1;
                if attempts <= 3 || attempts % 10 == 0 {
                    log::warn!(
                        "[coord] style pack hotkeys 第 {attempts} 次同步失败: {error}; 3s 后重试"
                    );
                }
                drop(registration);
                std::thread::sleep(std::time::Duration::from_secs(3));
            }
        }
    }
}

/// Rebuilds all style-pack hotkey registrations on the main thread against current prefs.
pub(super) fn sync_style_pack_hotkeys(inner: &Arc<Inner>) -> Result<(), String> {
    let entries = configured_style_pack_hotkeys(inner);
    let mut registrations = inner.style_pack_hotkeys.lock();
    replace_style_pack_hotkey_registrations(&entries, &mut registrations, |entry| {
        let (tx, rx) = mpsc::channel::<ComboHotkeyEvent>();
        let monitor = ComboHotkeyMonitor::start(entry.binding.clone(), tx).map_err(|error| {
            format!(
                "style pack hotkey {} registration failed: {error}",
                entry.pack_id
            )
        })?;
        let bridge_inner = Arc::clone(inner);
        let pack_id = entry.pack_id.clone();
        std::thread::Builder::new()
            .name("openless-style-pack-hotkey-bridge".into())
            .spawn(move || style_pack_hotkey_bridge_loop(bridge_inner, rx, pack_id))
            .map_err(|error| {
                format!(
                    "style pack hotkey {} bridge thread failed: {error}",
                    entry.pack_id
                )
            })?;
        Ok(StylePackHotkeyRegistration {
            binding: entry.binding.clone(),
            _monitor: monitor,
        })
    })
}

pub(super) fn try_sync_style_pack_hotkeys_on_main_thread(inner: &Arc<Inner>) -> Result<(), String> {
    let (result_tx, result_rx) = mpsc::sync_channel::<Result<(), String>>(1);
    let sync_inner = Arc::clone(inner);
    inner.host.run_on_main_thread(move || {
        let _ = result_tx.send(sync_style_pack_hotkeys(&sync_inner));
    })?;
    result_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .map_err(|_| "注册风格包快捷键超时".to_string())?
}

pub(super) fn sync_style_pack_hotkeys_on_main_thread(inner: &Arc<Inner>) {
    let sync_inner = Arc::clone(inner);
    if let Err(error) = inner.host.run_on_main_thread(move || {
        if let Err(error) = sync_style_pack_hotkeys(&sync_inner) {
            log::warn!("[coord] style pack hotkeys 主动同步失败: {error}");
        }
    }) {
        log::warn!("[coord] dispatch style pack hotkeys sync failed: {error}");
    }
}

pub(super) fn clear_style_pack_hotkeys_on_main_thread(inner: &Arc<Inner>) {
    let main_inner = Arc::clone(inner);
    if inner
        .host
        .run_on_main_thread(move || {
            main_inner.style_pack_hotkeys.lock().clear();
        })
        .is_err()
    {
        inner.style_pack_hotkeys.lock().clear();
    }
}

pub(super) fn style_pack_hotkey_bridge_loop(
    inner: Arc<Inner>,
    rx: mpsc::Receiver<ComboHotkeyEvent>,
    pack_id: String,
) {
    while let Ok(evt) = rx.recv() {
        if inner.shortcut_recording_active.load(Ordering::SeqCst) {
            continue;
        }
        if matches!(evt, ComboHotkeyEvent::Pressed { .. }) {
            handle_style_pack_hotkey_pressed(&inner, &pack_id);
        }
    }
}

pub(super) fn handle_style_pack_hotkey_pressed(inner: &Arc<Inner>, pack_id: &str) {
    let coord = Coordinator {
        inner: Arc::clone(inner),
    };
    match inner.host.activate_style_pack_by_id(&coord, pack_id) {
        Ok(pack) => {
            log::info!(
                "[coord] style pack hotkey activated {} ({})",
                pack.id,
                pack.name
            );
        }
        Err(error) => {
            log::warn!("[coord] style pack hotkey {pack_id} activation failed: {error}")
        }
    }
}

pub(super) fn is_builtin_translation_shift(binding: &crate::types::ShortcutBinding) -> bool {
    binding.modifiers.is_empty() && binding.primary.eq_ignore_ascii_case("shift")
}

pub(super) fn modifier_shortcut_triggers(
    inner: &Arc<Inner>,
) -> (
    Option<crate::types::HotkeyTrigger>,
    Option<crate::types::HotkeyTrigger>,
    Option<crate::types::HotkeyTrigger>,
) {
    let target = hotkey_runtime_target(inner);
    let translation_trigger = if is_builtin_translation_shift(&target.translation) {
        None
    } else {
        crate::shortcut_binding::legacy_modifier_trigger(&target.translation)
    };
    let selection_polish_trigger = target
        .selection_polish
        .as_ref()
        .and_then(crate::shortcut_binding::legacy_modifier_trigger);
    (None, selection_polish_trigger, translation_trigger)
}

/// Arms translation for the current session when target language is configured.
pub(super) async fn arm_translation_if_effective(inner: &Arc<Inner>) -> bool {
    let phase = inner.backend.snapshot().dictation.phase;
    if !matches!(
        phase,
        openless_core::DictationPhase::Starting | openless_core::DictationPhase::Recording
    ) {
        return false;
    }
    if let Err(error) = inner
        .backend
        .update_dictation_translation_requested(true)
        .await
    {
        log::warn!("[coord] failed to update active core translation state: {error}");
        return false;
    }
    let effective = inner.backend.snapshot().dictation.translation_active;
    log::info!("[coord] translation requested during {phase:?}, effective={effective}");
    effective
}

pub(super) fn hotkey_bridge_loop(inner: Arc<Inner>, rx: mpsc::Receiver<HotkeyEvent>) {
    while let Ok(evt) = rx.recv() {
        let debug_operation = DebugOperation::new(DebugProbe::P3);
        debug_operation.record(
            DebugEvent::Consumed,
            DebugOutcome::Observed,
            DebugFacts {
            kind: match &evt {
                HotkeyEvent::Pressed { .. } => DebugKind::Pressed,
                HotkeyEvent::Released { .. } => DebugKind::Released,
                _ => DebugKind::OtherEdge,
                },
                ..DebugFacts::default()
            },
        );
        if inner.shortcut_recording_active.load(Ordering::SeqCst) {
            debug_operation.record(
                DebugEvent::Returned,
                DebugOutcome::Skipped,
                DebugFacts::default(),
            );
            continue;
        }
        let inner_cloned = Arc::clone(&inner);
        match evt {
            HotkeyEvent::Pressed { at, press_id } => {
                let hold = matches!(
                    hotkey_runtime_target(&inner_cloned).dictation_mode,
                    crate::types::HotkeyMode::Hold
                ) && !(inner_cloned.backend.get_preferences().voice_activation_enabled
                    && inner_cloned.backend.get_preferences().voice_activation_hotkey_linked);
                debug_operation.record(
                    DebugEvent::Requested,
                    DebugOutcome::Observed,
                    DebugFacts {
                        flag: hold,
                        ..DebugFacts::default()
                    },
                );
                if hold {
                    let task_inner = Arc::clone(&inner_cloned);
                    let _ = inner_cloned.host.spawn(async move {
                        let _handler_scope = debug_operation.scope();
                        debug_operation.mark(DebugEvent::HandlerEntered);
                        handle_pressed_edge(&task_inner, at, press_id).await;
                        debug_operation.record(
                            DebugEvent::HandlerReturned,
                            DebugOutcome::Returned,
                            DebugFacts::default(),
                        );
                    });
                } else {
                    inner.host.block_on(async {
                        let _handler_scope = debug_operation.scope();
                        debug_operation.mark(DebugEvent::HandlerEntered);
                        handle_pressed_edge(&inner_cloned, at, press_id).await;
                        debug_operation.record(
                            DebugEvent::HandlerReturned,
                            DebugOutcome::Returned,
                            DebugFacts::default(),
                        );
                    });
                }
            }
            HotkeyEvent::Released { at, press_id, combined } => {
                if combined {
                    inner_cloned.backend.accept_voice_activation_hotkey_edge(
                        openless_core::DictationHotkeyEdge::Combined { at, press_id });
                }
                let hold = matches!(
                    hotkey_runtime_target(&inner_cloned).dictation_mode,
                    crate::types::HotkeyMode::Hold
                ) && !(inner_cloned.backend.get_preferences().voice_activation_enabled
                    && inner_cloned.backend.get_preferences().voice_activation_hotkey_linked);
                debug_operation.record(
                    DebugEvent::Requested,
                    DebugOutcome::Observed,
                    DebugFacts {
                        flag: hold,
                        ..DebugFacts::default()
                    },
                );
                if hold {
                    let task_inner = Arc::clone(&inner_cloned);
                    let _ = inner_cloned.host.spawn(async move {
                        let _handler_scope = debug_operation.scope();
                        debug_operation.mark(DebugEvent::HandlerEntered);
                        handle_released_edge(&task_inner, at, press_id).await;
                        debug_operation.record(
                            DebugEvent::HandlerReturned,
                            DebugOutcome::Returned,
                            DebugFacts::default(),
                        );
                    });
                } else {
                    inner.host.block_on(async {
                        let _handler_scope = debug_operation.scope();
                        debug_operation.mark(DebugEvent::HandlerEntered);
                        handle_released_edge(&inner_cloned, at, press_id).await;
                        debug_operation.record(
                            DebugEvent::HandlerReturned,
                            DebugOutcome::Returned,
                            DebugFacts::default(),
                        );
                    });
                }
            }
            HotkeyEvent::TranslationModifierPressed => {
                let translation_hotkey = hotkey_runtime_target(&inner_cloned).translation;
                if !is_builtin_translation_shift(&translation_hotkey)
                    && crate::shortcut_binding::legacy_modifier_trigger(&translation_hotkey).is_some()
                {
                    inner.host.block_on(async {
                        arm_translation_if_effective(&inner_cloned).await;
                    });
                }
            }
            HotkeyEvent::QaShortcutPressed => {}
        }
    }
}

pub(super) fn reset_shortcut_held_state(inner: &Arc<Inner>) {
    inner.window_hotkey_press_id.store(0, Ordering::SeqCst);
    if let Some(monitor) = inner.hotkey.lock().as_ref() {
        monitor.reset_held_state();
    }
    let target = hotkey_runtime_target(inner);
    if !is_builtin_translation_shift(&target.translation)
        && crate::shortcut_binding::legacy_modifier_trigger(&target.translation).is_none()
    {
        if let Some(monitor) = inner.translation_hotkey.lock().as_ref() {
            if let Err(e) = monitor.update_binding(target.translation.clone()) {
                log::warn!("[coord] reset translation hotkey latch failed: {e}");
            }
        }
    }
    if let Some(switch_style) = target.switch_style.as_ref() {
        if !is_modifier_only_shortcut(switch_style) {
            if let Some(monitor) = inner.switch_style_hotkey.lock().as_ref() {
                if let Err(e) = monitor.update_binding(switch_style.clone()) {
                    log::warn!("[coord] reset switch-style hotkey latch failed: {e}");
                }
            }
        }
    }
    if let Some(open_app) = target.open_app.as_ref() {
        if !is_modifier_only_shortcut(open_app) {
            if let Some(monitor) = inner.open_app_hotkey.lock().as_ref() {
                if let Err(e) = monitor.update_binding(open_app.clone()) {
                    log::warn!("[coord] reset open-app hotkey latch failed: {e}");
                }
            }
        }
    }
}

pub(super) async fn handle_window_hotkey_event(
    inner: &Arc<Inner>,
    event_type: String,
    key: String,
    code: String,
    repeat: bool,
) -> Result<(), String> {
    if inner.shortcut_recording_active.load(Ordering::SeqCst) {
        return Ok(());
    }
    if event_type == "keydown" && key == "Escape" {
        let panel_visible = inner.qa_context.is_panel_visible();
        let qa_active = inner
            .backend
            .services()
            .qa
            .snapshot()
            .await
            .map(|snapshot| snapshot.phase != openless_core::QaPhase::Idle)
            .unwrap_or(false);
        if panel_visible || qa_active {
            if let Err(error) = inner.backend.services().qa.cancel(None).await {
                log::warn!("[coord] QA cancellation from Escape failed: {error}");
            }
        } else {
            super::dictation::cancel_active_session(inner).await;
        }
        return Ok(());
    }

    {
        let _ = (inner, event_type, key, code, repeat);
        Ok(())
    }

}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn window_hotkey_fallback_enabled() -> bool {
    crate::types::HotkeyCapability::for_profile(&crate::build_identity::platform_profile())
        .explicit_fallback_available
}
