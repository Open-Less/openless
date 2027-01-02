use crate::{Desktop, Effect, MenuItem, Overlay, Picker, Surface, shell::Page as Route, ui::*};
use openless_facade::{
    assist::*,
    dictation::*,
    lifecycle::{CliIntent, HotkeyAction, LifecycleCommand},
    *,
};
use std::collections::BTreeMap;

mod ask;
mod assist;
mod capsule;
mod review;
mod tray;

#[derive(Default)]
struct Signal {
    levels: Vec<u16>,
    segments: BTreeMap<SequenceNo, String>,
}
#[derive(Default)]
pub(super) struct OverlayState {
    dictation: Option<DictationState>,
    pub activity: DictationActivity,
    session: Option<SessionId>,
    signal: Signal,
    pending: Option<(SessionId, Signal)>,
    show_style: bool,
    hide_at: Option<MonotonicTick>,
    language_picker: bool,
    picker: bool,
    feedback: Option<(&'static str, MonotonicTick)>,
    assist: Option<AssistState>,
    review: review::Review,
    instruction: String,
    prompt: String,
    coding_prompt: String,
    waiting_for: Option<SessionId>,
    ask: ask::Panel,
    queued: std::collections::VecDeque<AssistCommand>,
    show_qa: bool,
    computer: bool,
    server: String,
    tool: String,
    arguments: Vec<(String, String)>,
    pub web: bool,
    pub attachments: Vec<(LocationId, String)>,
    pub workspace: Option<(LocationId, String)>,
}
impl Desktop {
    pub(super) fn clear_transients(&mut self) {
        self.overlay.signal = Signal::default();
        self.overlay.pending = None;
        self.overlay.session = None;
        self.overlay.picker = false;
    }
    // A frame can contain the new session's first samples before its snapshot arrives.
    // Keep those samples separate until the authoritative session ID changes.
    fn signal(&mut self, session: SessionId) -> &mut Signal {
        if self.overlay.session == Some(session) {
            return &mut self.overlay.signal;
        }
        let entry = self
            .overlay
            .pending
            .get_or_insert_with(|| (session, Signal::default()));
        if entry.0 != session {
            *entry = (session, Signal::default())
        }
        &mut entry.1
    }
    fn current_session(&mut self, session: SessionId) {
        if self.overlay.session != Some(session) {
            self.overlay.signal = self
                .overlay
                .pending
                .take()
                .filter(|(s, _)| *s == session)
                .map(|(_, data)| data)
                .unwrap_or_default();
            self.overlay.picker = false;
            self.overlay.session = Some(session);
            self.overlay.show_style = false;
            self.overlay.hide_at = None;
            self.overlay.language_picker = false;
        }
    }
    pub(super) fn audio_level(&mut self, session: SessionId, per_mille: u16) {
        let samples = &mut self.signal(session).levels;
        if samples.len() == 11 {
            samples.remove(0);
        }
        samples.push(per_mille);
    }
    pub(super) fn transcript(&mut self, update: TranscriptUpdate) {
        let segments = &mut self.signal(update.session).segments;
        segments.insert(update.segment, update.text);
        while segments.len() > 64 {
            segments.pop_first();
        }
    }
    pub(crate) fn dictating(&self) -> bool {
        matches!(
            self.overlay.dictation,
            Some(DictationState::Listening { .. } | DictationState::Processing { .. })
        )
    }
    pub(super) fn show_dictation(&mut self, state: DictationState) {
        if self.overlay.dictation.as_ref() != Some(&state) {
            self.overlay.feedback = None;
            match &state {
                DictationState::Listening {
                    session,
                    level_per_mille,
                    ..
                } => {
                    self.current_session(*session);
                    if self.overlay.signal.levels.is_empty() {
                        self.audio_level(*session, *level_per_mille)
                    }
                }
                DictationState::DeliveryFinished { result, .. } => {
                    self.overlay_feedback(match result {
                        DeliveryOutcome::Applied(_) => "capsule.deliveryComplete",
                        DeliveryOutcome::DefinitelyUnapplied => "desktop.insertBlocked",
                        DeliveryOutcome::TargetChanged => "desktop.inputMoved",
                        DeliveryOutcome::OutcomeUnknown => "desktop.insertUnconfirmed",
                    })
                }
                DictationState::CopiedToClipboard(_) => self.overlay_feedback("common.copied"),
                DictationState::Idle => self.clear_transients(),
                _ => self.overlay.picker = false,
            }
        }
        self.overlay.dictation = Some(state)
    }
    fn overlay_feedback(&mut self, key: &'static str) {
        self.overlay.feedback = Some((
            key,
            MonotonicTick(self.env.uptime.0.saturating_add(4_000_000_000)),
        ))
    }
    pub(super) fn capsule_error(&mut self, key: &'static str) {
        if matches!(
            self.overlay.dictation,
            Some(
                DictationState::Listening { .. }
                    | DictationState::Processing { .. }
                    | DictationState::Delivering { .. }
            )
        ) {
            self.overlay_feedback(key)
        }
    }
    pub(super) fn expire_overlay(&mut self) {
        if self.overlay.hide_at.is_some_and(|t| t <= self.env.uptime) {
            self.overlay.hide_at = None;
            self.overlay.show_style = false;
        }
        if self
            .overlay
            .feedback
            .is_some_and(|(_, expiry)| expiry <= self.env.uptime)
        {
            self.overlay.feedback = None
        }
    }
    pub(super) fn close_surface(&mut self, surface: Surface) {
        match surface {
            Surface::Main => {
                self.guard_editor_exit(|d| {
                    d.end_market_sign_in();
                    d.hide_main();
                    d.cancel_dialog();
                    d.leave_history();
                    d.effects.push(Effect::HideMain);
                });
            }
            Surface::Capsule => {
                self.overlay.picker = false;
                self.overlay.feedback = None
            }
            Surface::Assistant | Surface::Preview => self.dismiss_assist(),
            Surface::Tray => {}
            Surface::Suggestions => self.dismiss_suggestions(),
        }
    }
    fn retarget(&mut self, session: SessionId, target: DictationTarget) {
        self.overlay.picker = false;
        self.command(Command::Dictation(DictationCommand::Retarget {
            session,
            target,
        }))
    }
}
