//! Revision history for an active selection edit preview.
//!
//! Revisions form a single linear stack with a movable cursor. Stepping
//! backward (undo) keeps forward revisions available for stepping forward
//! (redo), while recording a new revision from a non-tip cursor truncates the
//! forward redo branch.

/// Immutable snapshot of the current preview text and navigation state.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewRevision {
    pub text: String,
    pub can_undo: bool,
    pub can_redo: bool,
}

/// Ordered revision history owned by a live selection preview session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewRevisions {
    versions: Vec<String>,
    cursor: usize,
}

impl PreviewRevisions {
    pub fn new(initial: String) -> Self {
        Self {
            versions: vec![initial],
            cursor: 0,
        }
    }

    pub fn current(&self) -> &str {
        &self.versions[self.cursor]
    }

    pub fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    pub fn can_redo(&self) -> bool {
        self.cursor + 1 < self.versions.len()
    }

    pub fn revision(&self) -> PreviewRevision {
        PreviewRevision {
            text: self.current().to_string(),
            can_undo: self.can_undo(),
            can_redo: self.can_redo(),
        }
    }

    /// Record a successful revision output, optionally recording a manually
    /// edited base text beforehand when it differs from the current revision.
    /// Truncates any redo branch beyond the current cursor.
    pub fn record_revision(
        &mut self,
        edited_base: Option<String>,
        output: String,
    ) -> PreviewRevision {
        self.versions.truncate(self.cursor + 1);
        if let Some(base) = edited_base {
            if base != self.versions[self.cursor] {
                self.versions.push(base);
                self.cursor = self.versions.len() - 1;
            }
        }
        if output != self.versions[self.cursor] {
            self.versions.push(output);
            self.cursor = self.versions.len() - 1;
        }
        self.revision()
    }

    /// Append a new output version from the current cursor, truncating any
    /// forward redo branch.
    pub fn push(&mut self, output: String) -> PreviewRevision {
        self.record_revision(None, output)
    }

    /// Move one step backward (`redo == false`) or forward (`redo == true`).
    /// Returns `None` without mutating state when already at that boundary.
    pub fn step(&mut self, redo: bool) -> Option<PreviewRevision> {
        if redo {
            if !self.can_redo() {
                return None;
            }
            self.cursor += 1;
        } else {
            if !self.can_undo() {
                return None;
            }
            self.cursor -= 1;
        }
        Some(self.revision())
    }

    pub fn undo(&mut self) -> Option<PreviewRevision> {
        self.step(false)
    }

    pub fn redo(&mut self) -> Option<PreviewRevision> {
        self.step(true)
    }

    /// Replace the active version in place without adding an undo step.
    pub fn replace_current(&mut self, text: String) {
        self.versions[self.cursor] = text;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v1_v2_v3_undo_redo_undo_then_fork_truncates_redo_branch() {
        let mut history = PreviewRevisions::new("V1".into());
        assert_eq!(
            history.revision(),
            PreviewRevision {
                text: "V1".into(),
                can_undo: false,
                can_redo: false,
            }
        );
        assert_eq!(history.undo(), None);
        assert_eq!(history.redo(), None);

        assert_eq!(
            history.record_revision(Some("V1".into()), "V2".into()),
            PreviewRevision {
                text: "V2".into(),
                can_undo: true,
                can_redo: false,
            }
        );
        assert_eq!(
            history.record_revision(Some("V2".into()), "V3".into()),
            PreviewRevision {
                text: "V3".into(),
                can_undo: true,
                can_redo: false,
            }
        );

        assert_eq!(
            history.undo(),
            Some(PreviewRevision {
                text: "V2".into(),
                can_undo: true,
                can_redo: true,
            })
        );
        assert_eq!(
            history.redo(),
            Some(PreviewRevision {
                text: "V3".into(),
                can_undo: true,
                can_redo: false,
            })
        );
        assert_eq!(history.redo(), None);
        assert_eq!(
            history.undo(),
            Some(PreviewRevision {
                text: "V2".into(),
                can_undo: true,
                can_redo: true,
            })
        );

        // Fork from V2 drops V3.
        assert_eq!(
            history.record_revision(Some("V2".into()), "V4".into()),
            PreviewRevision {
                text: "V4".into(),
                can_undo: true,
                can_redo: false,
            }
        );
        assert_eq!(history.redo(), None);
        assert_eq!(
            history.undo(),
            Some(PreviewRevision {
                text: "V2".into(),
                can_undo: true,
                can_redo: true,
            })
        );
        assert_eq!(
            history.undo(),
            Some(PreviewRevision {
                text: "V1".into(),
                can_undo: false,
                can_redo: true,
            })
        );
        assert_eq!(history.undo(), None);
        assert_eq!(history.redo().unwrap().text, "V2");
        assert_eq!(history.redo().unwrap().text, "V4");
    }

    #[test]
    fn manual_edit_is_recorded_before_output_and_truncates_redo() {
        let mut history = PreviewRevisions::new("V1".into());
        history.push("V2".into());
        history.push("V3".into());
        assert_eq!(history.undo().unwrap().text, "V2");

        // User edits V2 -> V2_manual and runs a revision yielding V4.
        let revised = history.record_revision(Some("V2_manual".into()), "V4".into());
        assert_eq!(
            revised,
            PreviewRevision {
                text: "V4".into(),
                can_undo: true,
                can_redo: false,
            }
        );
        assert_eq!(history.redo(), None);
        assert_eq!(history.undo().unwrap().text, "V2_manual");
        assert_eq!(history.undo().unwrap().text, "V2");
        assert_eq!(history.undo().unwrap().text, "V1");
        assert_eq!(history.undo(), None);
        assert_eq!(history.redo().unwrap().text, "V2");
        assert_eq!(history.redo().unwrap().text, "V2_manual");
        assert_eq!(history.redo().unwrap().text, "V4");
    }

    #[test]
    fn identical_output_avoids_noop_duplicates_while_truncating_redo() {
        let mut history = PreviewRevisions::new("V1".into());
        history.push("V2".into());
        assert_eq!(history.undo().unwrap().text, "V1");

        // Unchanged output from V1 still truncates V2 and avoids [V1, V1].
        let rev = history.record_revision(Some("V1".into()), "V1".into());
        assert_eq!(
            rev,
            PreviewRevision {
                text: "V1".into(),
                can_undo: false,
                can_redo: false,
            }
        );

        // Manual edit echoed verbatim by the model records the manual edit once.
        let rev = history.record_revision(Some("V1_manual".into()), "V1_manual".into());
        assert_eq!(
            rev,
            PreviewRevision {
                text: "V1_manual".into(),
                can_undo: true,
                can_redo: false,
            }
        );
        assert_eq!(history.undo().unwrap().text, "V1");
        assert_eq!(history.undo(), None);
    }

    #[test]
    fn replace_current_updates_active_slot_without_adding_history() {
        let mut history = PreviewRevisions::new("V1".into());
        history.push("V2".into());
        history.replace_current("V2_corrected".into());
        assert_eq!(history.current(), "V2_corrected");
        assert!(history.can_undo());
        assert!(!history.can_redo());
        assert_eq!(history.undo().unwrap().text, "V1");
        assert_eq!(history.redo().unwrap().text, "V2_corrected");
    }
}
