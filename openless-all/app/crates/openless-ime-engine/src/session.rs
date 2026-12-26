//! Input session state and generation validation (implementation plan §3.1).
//!
//! [`SessionTracker`] owns the active [`SessionId`]. Async and cross-layer
//! results (recall batches, cloud candidates, predictions, voice drafts and
//! editor writes) carry the session snapshot they were produced under.
//! [`SessionTracker::verify`] and [`SessionTracker::accept_result`] reject a
//! result when **any** session field differs, so stale results can never be
//! written into a new composition, a new editor box or after an input
//! revision has advanced.

use crate::protocol::{EditorSnapshot, InputEvent, SessionId};

/// Which [`SessionId`] field caused a result to be rejected as stale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SessionField {
    EditorEpoch,
    CompositionId,
    InputRevision,
    LayoutGeneration,
    ResourceGeneration,
}

/// A result tagged with a generation that no longer matches the active session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StaleSession {
    /// First field that differed from the active session.
    pub field: SessionField,
    /// Value held by the active session.
    pub expected: u64,
    /// Value carried by the rejected result.
    pub got: u64,
    /// Active session at rejection time.
    pub current: SessionId,
    /// Session snapshot carried by the rejected result.
    pub submitted: SessionId,
}

impl std::fmt::Display for StaleSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "stale session rejected on {:?}: expected {}, got {}",
            self.field, self.expected, self.got
        )
    }
}

impl std::error::Error for StaleSession {}

/// Proof that a [`SessionId`] matched the active session during validation.
///
/// Commit paths should take a `VerifiedSession` (or re-verify) so that an
/// unvalidated result cannot reach the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VerifiedSession {
    session: SessionId,
}

impl VerifiedSession {
    /// Returns the verified session snapshot.
    pub const fn session(self) -> SessionId {
        self.session
    }
}

/// Tracks the active input session and its generation counters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionTracker {
    current: SessionId,
}

impl SessionTracker {
    /// Starts an unbound tracker at [`SessionId::INITIAL`].
    pub const fn new() -> Self {
        Self {
            current: SessionId::INITIAL,
        }
    }

    /// Starts a tracker from an existing session snapshot.
    pub const fn from_session(session: SessionId) -> Self {
        Self { current: session }
    }

    /// Returns the active session snapshot.
    pub const fn current(&self) -> SessionId {
        self.current
    }

    /// `true` only when every field matches the active session.
    pub fn is_current(&self, submitted: SessionId) -> bool {
        self.current == submitted
    }

    /// Validates a tagged result against the active session.
    ///
    /// Any mismatched field — older or otherwise — is rejected as stale.
    pub fn verify(&self, submitted: SessionId) -> Result<VerifiedSession, StaleSession> {
        let current = self.current;
        let checks = [
            (
                SessionField::EditorEpoch,
                current.editor_epoch,
                submitted.editor_epoch,
            ),
            (
                SessionField::CompositionId,
                current.composition_id,
                submitted.composition_id,
            ),
            (
                SessionField::InputRevision,
                current.input_revision,
                submitted.input_revision,
            ),
            (
                SessionField::LayoutGeneration,
                current.layout_generation,
                submitted.layout_generation,
            ),
            (
                SessionField::ResourceGeneration,
                current.resource_generation,
                submitted.resource_generation,
            ),
        ];
        for (field, expected, got) in checks {
            if expected != got {
                return Err(StaleSession {
                    field,
                    expected,
                    got,
                    current,
                    submitted,
                });
            }
        }
        Ok(VerifiedSession { session: current })
    }

    /// Accepts a result only if its session is still current; stale results
    /// are dropped instead of being surfaced or committed.
    pub fn accept_result<T>(&self, submitted: SessionId, payload: T) -> Option<T> {
        self.is_current(submitted).then_some(payload)
    }

    /// Filters a batch of tagged results, keeping only those tagged with the
    /// active session and discarding every stale result.
    pub fn retain_current<T>(&self, results: impl IntoIterator<Item = (SessionId, T)>) -> Vec<T> {
        results
            .into_iter()
            .filter_map(|(session, payload)| self.accept_result(session, payload))
            .collect()
    }

    /// Binds a new editor connection / input box.
    ///
    /// Advances `editor_epoch`, `composition_id` and `input_revision` so no
    /// result produced for the previous box can be written into the new one.
    pub fn bind_editor(&mut self) -> SessionId {
        self.current.editor_epoch += 1;
        self.current.composition_id += 1;
        self.bump_input();
        self.current
    }

    /// Advances the keyboard layout generation (monotonic: stale lower
    /// generations are ignored). Pending touch results tagged with the old
    /// layout are invalidated by the changed `layout_generation`.
    pub fn set_layout_generation(&mut self, generation: u64) -> SessionId {
        if generation > self.current.layout_generation {
            self.current.layout_generation = generation;
        }
        self.current
    }

    /// Advances the resource / model generation (monotonic: stale lower
    /// generations are ignored). Candidates tagged with the old
    /// `resource_generation` are invalidated.
    pub fn set_resource_generation(&mut self, generation: u64) -> SessionId {
        if generation > self.current.resource_generation {
            self.current.resource_generation = generation;
        }
        self.current
    }

    /// Applies one protocol event and returns the resulting active session.
    ///
    /// - Modifier key-downs and all key-ups leave the session unchanged.
    /// - Input-producing key-downs, deletes, cursor/selection moves and voice
    ///   drafts advance `input_revision`.
    /// - Commit events and [`InputEvent::Reset`] close the composition
    ///   (`composition_id` advances) and advance `input_revision`.
    /// - [`InputEvent::EditorSnapshot`] with a newer `editor_epoch` adopts the
    ///   snapshot's session as a new editor box; a snapshot from an older
    ///   `editor_epoch` is ignored; a same-editor snapshot advances
    ///   `input_revision` because editor text/selection may have changed.
    pub fn apply_input_event(&mut self, event: &InputEvent) -> SessionId {
        match event {
            InputEvent::KeyDown { key, .. } => {
                if !key.is_modifier() {
                    self.bump_input();
                }
            }
            InputEvent::KeyUp { .. } => {}
            InputEvent::Delete { .. }
            | InputEvent::MoveCursor { .. }
            | InputEvent::SelectionChanged { .. }
            | InputEvent::VoiceDraft { .. } => self.bump_input(),
            InputEvent::CommitCandidate { .. } | InputEvent::CommitRaw | InputEvent::Reset => {
                self.current.composition_id += 1;
                self.bump_input();
            }
            InputEvent::EditorSnapshot(snapshot) => self.observe_editor_snapshot(snapshot),
        }
        self.current
    }

    fn bump_input(&mut self) {
        self.current.input_revision += 1;
    }

    fn observe_editor_snapshot(&mut self, snapshot: &EditorSnapshot) {
        let snap = snapshot.session;
        if snap.editor_epoch > self.current.editor_epoch {
            // New editor box: adopt its generation wholesale so every result
            // tagged for the previous box is rejected, then mark the snapshot
            // itself as a consumed context change.
            self.current = snap;
            self.bump_input();
        } else if snap.editor_epoch == self.current.editor_epoch {
            // Same editor: external text/selection change invalidates pending
            // results. Layout/resource generations stay backend-owned.
            self.bump_input();
        }
        // Older editor_epoch: stale snapshot from a previous editor, ignored.
    }
}

impl Default for SessionTracker {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{AudioRange, CandidateId, DeleteGranularity, FieldKind, KeyCode};

    fn key_event(ch: char) -> InputEvent {
        InputEvent::KeyDown {
            key: KeyCode::Char(ch),
            touch: None,
        }
    }

    #[test]
    fn fresh_tracker_matches_initial_session_only() {
        let tracker = SessionTracker::new();
        assert_eq!(tracker.current(), SessionId::INITIAL);
        assert!(tracker.is_current(SessionId::INITIAL));
        assert!(tracker.verify(SessionId::INITIAL).is_ok());
    }

    #[test]
    fn every_session_field_must_match() {
        let base = SessionId::new(3, 5, 9, 2, 7);
        let tracker = SessionTracker::from_session(base);
        assert_eq!(
            tracker.verify(base).unwrap().session(),
            base,
            "exact snapshot must verify"
        );

        let mutations: [(SessionField, SessionId); 5] = [
            (
                SessionField::EditorEpoch,
                SessionId {
                    editor_epoch: 2,
                    ..base
                },
            ),
            (
                SessionField::CompositionId,
                SessionId {
                    composition_id: 4,
                    ..base
                },
            ),
            (
                SessionField::InputRevision,
                SessionId {
                    input_revision: 8,
                    ..base
                },
            ),
            (
                SessionField::LayoutGeneration,
                SessionId {
                    layout_generation: 1,
                    ..base
                },
            ),
            (
                SessionField::ResourceGeneration,
                SessionId {
                    resource_generation: 6,
                    ..base
                },
            ),
        ];

        for (field, submitted) in mutations {
            let err = tracker.verify(submitted).unwrap_err();
            assert_eq!(err.field, field);
            assert_eq!(err.current, base);
            assert_eq!(err.submitted, submitted);
            assert!(!tracker.is_current(submitted));
        }
    }

    #[test]
    fn future_generation_is_also_rejected() {
        let tracker = SessionTracker::from_session(SessionId::new(1, 1, 1, 1, 1));
        let future = SessionId::new(1, 1, 2, 1, 1);
        let err = tracker.verify(future).unwrap_err();
        assert_eq!(err.field, SessionField::InputRevision);
        assert_eq!(err.expected, 1);
        assert_eq!(err.got, 2);
    }

    #[test]
    fn apply_input_event_advances_revision_for_editing_keys() {
        let mut tracker = SessionTracker::new();
        let after_key = tracker.apply_input_event(&key_event('n'));
        assert_eq!(after_key.input_revision, 1);
        assert_eq!(after_key.composition_id, 0);
        assert_eq!(after_key.editor_epoch, 0);

        let after_delete = tracker.apply_input_event(&InputEvent::Delete {
            granularity: DeleteGranularity::Character,
        });
        assert_eq!(after_delete.input_revision, 2);

        let after_move = tracker.apply_input_event(&InputEvent::MoveCursor { position: 3 });
        assert_eq!(after_move.input_revision, 3);

        let after_selection =
            tracker.apply_input_event(&InputEvent::SelectionChanged { start: 0, end: 2 });
        assert_eq!(after_selection.input_revision, 4);

        let after_draft = tracker.apply_input_event(&InputEvent::VoiceDraft {
            draft_id: 1,
            text: "draft".into(),
            audio_range: AudioRange { start: 0, end: 10 },
        });
        assert_eq!(after_draft.input_revision, 5);
    }

    #[test]
    fn modifier_key_and_key_up_do_not_invalidate_session() {
        let mut tracker = SessionTracker::new();
        let before = tracker.current();
        assert_eq!(before.input_revision, 0);

        let after_modifier = tracker.apply_input_event(&InputEvent::KeyDown {
            key: KeyCode::Shift,
            touch: None,
        });
        assert_eq!(after_modifier, before);

        let after_key_up = tracker.apply_input_event(&InputEvent::KeyUp {
            key: KeyCode::Char('n'),
        });
        assert_eq!(after_key_up, before);
    }

    #[test]
    fn commit_and_reset_close_composition() {
        let mut tracker = SessionTracker::new();
        tracker.apply_input_event(&key_event('n'));
        let before_commit = tracker.current();
        assert_eq!(before_commit.composition_id, 0);
        assert_eq!(before_commit.input_revision, 1);

        let after_commit = tracker.apply_input_event(&InputEvent::CommitCandidate {
            candidate_id: CandidateId(1),
        });
        assert_eq!(after_commit.composition_id, 1);
        assert_eq!(after_commit.input_revision, 2);
        assert!(tracker.verify(before_commit).is_err());

        let after_raw = tracker.apply_input_event(&InputEvent::CommitRaw);
        assert_eq!(after_raw.composition_id, 2);
        assert_eq!(after_raw.input_revision, 3);

        let after_reset = tracker.apply_input_event(&InputEvent::Reset);
        assert_eq!(after_reset.composition_id, 3);
        assert_eq!(after_reset.input_revision, 4);
    }

    #[test]
    fn stale_candidate_batch_is_discarded_after_next_key() {
        let mut tracker = SessionTracker::new();
        let batch_session = tracker.apply_input_event(&key_event('w'));
        let pending = vec![
            (batch_session, "未".to_owned()),
            (batch_session, "问".to_owned()),
        ];

        // A newer key arrives before the slow batch returns.
        tracker.apply_input_event(&key_event('e'));

        let accepted: Vec<String> = tracker.retain_current(pending);
        assert!(accepted.is_empty(), "stale batch must not reach candidates");

        let current = tracker.current();
        assert_eq!(
            tracker.accept_result(batch_session, "stale-write"),
            None,
            "stale result must not be written into the input box"
        );
        assert_eq!(
            tracker.accept_result(current, "fresh"),
            Some("fresh"),
            "current result is accepted"
        );
        assert_eq!(
            tracker.verify(batch_session).unwrap_err().field,
            SessionField::InputRevision
        );
    }

    #[test]
    fn new_editor_box_rejects_results_from_previous_box() {
        let mut tracker = SessionTracker::new();
        let old_box = tracker.apply_input_event(&key_event('a'));
        let old_batch = vec![(old_box, "old")];

        let new_box = tracker.bind_editor();
        assert_eq!(new_box.editor_epoch, old_box.editor_epoch + 1);
        assert!(new_box.composition_id > old_box.composition_id);
        assert_ne!(new_box.input_revision, old_box.input_revision);

        assert!(tracker.retain_current(old_batch).is_empty());
        let err = tracker.verify(old_box).unwrap_err();
        assert_eq!(err.field, SessionField::EditorEpoch);
    }

    #[test]
    fn layout_generation_change_invalidates_touch_results() {
        let mut tracker = SessionTracker::new();
        let old_layout = tracker.current();

        let new_layout = tracker.set_layout_generation(4);
        assert_eq!(new_layout.layout_generation, 4);
        let err = tracker.verify(old_layout).unwrap_err();
        assert_eq!(err.field, SessionField::LayoutGeneration);

        // Stale lower generations are ignored.
        assert_eq!(tracker.set_layout_generation(2).layout_generation, 4);
        assert!(tracker.verify(new_layout).is_ok());
    }

    #[test]
    fn resource_generation_change_invalidates_old_model_results() {
        let mut tracker = SessionTracker::new();
        let old_resources = tracker.current();

        let new_resources = tracker.set_resource_generation(2);
        assert_eq!(new_resources.resource_generation, 2);
        let err = tracker.verify(old_resources).unwrap_err();
        assert_eq!(err.field, SessionField::ResourceGeneration);

        assert_eq!(tracker.set_resource_generation(1).resource_generation, 2);
        assert!(tracker.verify(new_resources).is_ok());
    }

    #[test]
    fn editor_snapshot_binding_and_staleness() {
        let mut tracker = SessionTracker::new();
        let snapshot = |editor_epoch: u64, input_revision: u64| {
            InputEvent::EditorSnapshot(EditorSnapshot {
                session: SessionId::new(editor_epoch, 2, input_revision, 3, 4),
                text_before_cursor: String::new(),
                text_after_cursor: String::new(),
                selection_start: 0,
                selection_end: 0,
                field_kind: FieldKind::Normal,
            })
        };

        // A newer editor epoch binds the new box and consumes the snapshot.
        let bound = tracker.apply_input_event(&snapshot(2, 1));
        assert_eq!(bound.editor_epoch, 2);
        assert_eq!(bound.composition_id, 2);
        assert_eq!(bound.input_revision, 2);
        assert_eq!(bound.layout_generation, 3);
        assert_eq!(bound.resource_generation, 4);

        // Same editor epoch: only the input revision advances.
        let same_editor = tracker.apply_input_event(&snapshot(2, 2));
        assert_eq!(same_editor.composition_id, 2);
        assert_eq!(same_editor.input_revision, 3);

        // Snapshot from a previous editor is ignored entirely.
        let stale = tracker.apply_input_event(&snapshot(1, 99));
        assert_eq!(stale, tracker.current());
        assert_eq!(stale.editor_epoch, 2);
        assert_eq!(stale.input_revision, 3);
    }

    #[test]
    fn display_reports_mismatched_field() {
        let tracker = SessionTracker::from_session(SessionId::new(1, 0, 0, 0, 0));
        let err = tracker.verify(SessionId::new(0, 0, 0, 0, 0)).unwrap_err();
        assert!(err.to_string().contains("EditorEpoch"));
    }
}
