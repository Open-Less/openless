use super::{stop_monitor, HotkeyRuntimeDeps};
use openless_core::shift_translation::{ShiftTranslationContext, ShiftTranslationGesture};
use openless_core::{DictationHotkeyEdge, OpenLessBackend};
use openless_linux_host::LinuxHotkeyEvent;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn dispatch_edge(
    backend: &Arc<OpenLessBackend>,
    runtime: &tokio::runtime::Runtime,
    edge: DictationHotkeyEdge,
    translation_requested: bool,
) {
    let _entered = runtime.enter();
    let pending = backend.submit_dictation_hotkey_edge(
        edge,
        openless_core::DictationStartOptions {
            translation_requested,
            ..Default::default()
        },
    );
    runtime.spawn(async move {
        if let Err(error) = pending.await {
            log::warn!("[hotkey] dictation edge failed: {error}");
        }
    });
}

pub(super) struct EventDispatcher<'a> {
    deps: &'a HotkeyRuntimeDeps,
    translation_at: Option<Instant>,
    shift: ShiftTranslationGesture,
    quick_note_gate: Arc<tokio::sync::Mutex<()>>,
}

impl<'a> EventDispatcher<'a> {
    pub(super) fn new(deps: &'a HotkeyRuntimeDeps) -> Self {
        Self {
            deps,
            translation_at: None,
            shift: ShiftTranslationGesture::default(),
            quick_note_gate: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    pub(super) fn clear_translation_arm(&mut self) {
        self.translation_at = None;
        self.shift.reset();
    }

    pub(super) fn dispatch_all(&mut self, events: impl IntoIterator<Item = LinuxHotkeyEvent>) {
        for event in events {
            self.dispatch(event);
        }
    }

    fn dispatch(&mut self, event: LinuxHotkeyEvent) {
        if openless_linux_host::session_lifecycle::capture_blocked() {
            self.clear_translation_arm();
            // Consume terminal edges to retire pre-lock key state. An
            // interruption must not latch Auto or complete a short press.
            if let LinuxHotkeyEvent::DictationReleased { press_id, at, .. } = event {
                for edge in [
                    DictationHotkeyEdge::Combined { press_id, at },
                    DictationHotkeyEdge::Released { press_id, at },
                ] {
                    dispatch_edge(&self.deps.backend, &self.deps.runtime, edge, false);
                }
            }
            return;
        }
        match event {
            LinuxHotkeyEvent::DictationPressed { press_id, at, .. } => {
                stop_monitor(&self.deps.mic_monitor);
                dispatch_edge(
                    &self.deps.backend,
                    &self.deps.runtime,
                    DictationHotkeyEdge::Pressed { press_id, at },
                    self.translation_at.take().is_some_and(|armed| {
                        at.saturating_duration_since(armed) < Duration::from_secs(1)
                    }),
                );
            }
            LinuxHotkeyEvent::DictationReleased { press_id, at, .. } => dispatch_edge(
                &self.deps.backend,
                &self.deps.runtime,
                DictationHotkeyEdge::Released { press_id, at },
                false,
            ),
            LinuxHotkeyEvent::DictationCombined { press_id, at, .. } => dispatch_edge(
                &self.deps.backend,
                &self.deps.runtime,
                DictationHotkeyEdge::Combined { press_id, at },
                false,
            ),
            LinuxHotkeyEvent::SelectionPolishPressed => {
                if self.deps.voice_edit.take_arm()
                    && self.deps.backend.get_preferences().voice_edit_enabled
                {
                    let event = match self.deps.runtime.block_on(self.deps.voice_edit.capture()) {
                        Ok(()) => crate::DesktopEvent::VoiceEdit,
                        Err(error) => {
                            crate::DesktopEvent::Action(openless_core::HostAction::Notify(error))
                        }
                    };
                    let _ = self.deps.host_events.try_send(event);
                    return;
                }
                if !self.deps.headless {
                    let _ = self
                        .deps
                        .host_events
                        .try_send(crate::DesktopEvent::SelectionPressed(Instant::now()));
                    return;
                }
                let backend = Arc::clone(&self.deps.backend);
                self.deps.runtime.spawn(async move {
                    match backend
                        .services()
                        .selection
                        .begin_polish(openless_core::SelectionPolishRequest {
                            selected_text: None,
                            mode: openless_core::PolishMode::Raw,
                            instruction: None,
                        })
                        .await
                    {
                        Ok(session) => {
                            log::info!("[selection] polished selection session {session}");
                            if let Ok(snapshot) = backend.services().selection.snapshot().await {
                                if snapshot.session_id == Some(session)
                                    && snapshot.phase == openless_core::SelectionPhase::Preview
                                {
                                    if let Err(error) =
                                        backend.services().selection.confirm(session, None).await
                                    {
                                        log::warn!(
                                            "[selection] headless preview auto-confirm failed: {error}"
                                        );
                                    }
                                }
                            }
                        }
                        Err(error) => {
                            log::warn!("[selection] polish failed: {error}");
                        }
                    }
                });
            }
            LinuxHotkeyEvent::QaPressed => {}
            LinuxHotkeyEvent::OpenAppPressed => {
                let _ = self
                    .deps
                    .backend
                    .request_host_action(openless_core::HostAction::ShowMain);
            }
            LinuxHotkeyEvent::RecordingEnterFinish => {
                if let Some(session_id) = self.deps.backend.dictation_enter_finish_target() {
                    let backend = self.deps.backend.clone();
                    self.deps.runtime.spawn(async move {
                        if let Err(error) = backend.finish_dictation_by_enter(session_id).await {
                            log::warn!("[hotkey] enter finish declined: {error}");
                        }
                    });
                }
            }
            LinuxHotkeyEvent::SkipAutoStylePressed => {
                if let Some(target) = self.deps.backend.dictation_style_target() {
                    if let Err(error) = self
                        .deps
                        .backend
                        .toggle_dictation_style_for_session(target.session_id)
                    {
                        log::warn!("[hotkey] {error}");
                    }
                }
            }
            LinuxHotkeyEvent::SwitchStylePressed => {
                if let Err(error) = self.deps.backend.activate_previous_style_pack() {
                    log::warn!("[hotkey] {error}");
                }
            }
            LinuxHotkeyEvent::StylePackPressed { symbol, states } => {
                let prefs = self.deps.backend.get_preferences();
                if let Some(binding) = prefs.style_pack_hotkeys.iter().find(|entry| {
                    openless_linux_host::shortcut_to_raw(&entry.binding).ok()
                        == Some((symbol, states))
                }) {
                    if let Err(error) = self.deps.backend.activate_style_pack(&binding.pack_id) {
                        log::warn!("[hotkey] {error}");
                    }
                }
            }
            LinuxHotkeyEvent::QuickNotePressed => {
                stop_monitor(&self.deps.mic_monitor);
                let backend = self.deps.backend.clone();
                let gate = self.quick_note_gate.clone();
                self.deps.runtime.spawn(async move {
                    let Ok(_guard) = gate.try_lock() else { return };
                    let snapshot = backend.snapshot().dictation;
                    let target = backend.dictation_output_target();
                    let result = match snapshot.session_id {
                        Some(_)
                            if matches!(
                                snapshot.phase,
                                openless_core::DictationPhase::Starting
                                    | openless_core::DictationPhase::Recording
                            ) && matches!(
                                target,
                                Some(
                                    openless_core::DictationOutputTarget::QuickNote
                                        | openless_core::DictationOutputTarget::Undecided
                                )
                            ) =>
                        {
                            backend
                                .stop_dictation_with_options(openless_core::DictationStopOptions {
                                    quick_note: Some(true),
                                    ..Default::default()
                                })
                                .await
                                .map(|_| ())
                        }
                        Some(_) => return,
                        None => backend
                            .start_dictation_with_options(openless_core::DictationStartOptions {
                                output_target: openless_core::DictationOutputTarget::QuickNote,
                                ..Default::default()
                            })
                            .await
                            .map(|_| ()),
                    };
                    if let Err(error) = result {
                        log::warn!("[quick note] {error}");
                    }
                });
            }
            LinuxHotkeyEvent::TranslationPressed {
                symbol: 0,
                pressed: false,
                ..
            } => {
                self.shift.reset();
            }
            LinuxHotkeyEvent::TranslationPressed {
                symbol: symbol @ (0xffe1 | 0xffe2),
                states: 0,
                pressed,
                at,
            } => {
                // Native listeners send a cancelled release (zero keysym)
                // on any companion key, focus loss or ownership change.
                let core = &self.deps.backend;
                if let Some(capture) = self.shift.observe(
                    ShiftTranslationContext::for_recording(core),
                    symbol as u16,
                    true,
                    pressed,
                    false,
                    at,
                ) {
                    if let Err(error) =
                        core.toggle_dictation_translation_for_session(capture.session_id)
                    {
                        log::warn!("[hotkey] translation tap declined: {:?}", error.code);
                    }
                }
            }
            LinuxHotkeyEvent::TranslationPressed {
                pressed: true, at, ..
            } => {
                if self.deps.backend.snapshot().dictation.session_id.is_some() {
                    let backend = self.deps.backend.clone();
                    self.deps.runtime.spawn(async move {
                        let _ = backend.update_dictation_translation_requested(true).await;
                    });
                } else {
                    self.translation_at = Some(at);
                }
            }
            LinuxHotkeyEvent::TranslationPressed { pressed: false, .. } => {}
        }
    }
}
