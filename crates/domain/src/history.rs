//! Independent retention budgets for dictation and Ask. The repository
//! feeds records newest first and supplies the age decision from its clock.

use serde::{Deserialize, Serialize};

pub const HISTORY_CAP: usize = 200;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum HistorySource {
    #[default]
    Voice,
    Qa,
    QuickNote,
    SelectionPolish,
    SelectionVoiceEdit,
    VoiceEdit,
}

pub struct Retention {
    ask: bool,
    remaining: usize,
}

impl Retention {
    pub fn for_write(source: HistorySource, max_entries: Option<u32>) -> Self {
        Self {
            ask: source == HistorySource::Qa,
            remaining: max_entries.map_or(HISTORY_CAP, |n| (n as usize).clamp(5, HISTORY_CAP)),
        }
    }

    /// Unknown sources belong to a newer client. They never consume the
    /// current client's budget. Pending work must survive until settlement.
    pub fn keep_next(
        &mut self,
        source: Option<HistorySource>,
        status: Option<&str>,
        expired: bool,
    ) -> bool {
        let Some(source) = source else { return true };
        if self.ask != (source == HistorySource::Qa)
            || source == HistorySource::QuickNote
            || (!self.ask && matches!(status, Some("recording" | "selectionProcessing")))
        {
            return true;
        }
        if expired || self.remaining == 0 {
            return false;
        }
        self.remaining -= 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_and_protected_entries_do_not_spend_the_other_entries_budget() {
        use HistorySource::*;
        let mut ordinary = Retention::for_write(Voice, Some(1));
        assert!(ordinary.keep_next(None, None, true));
        assert!(ordinary.keep_next(Some(QuickNote), None, true));
        assert!(ordinary.keep_next(Some(Qa), None, true));
        assert!(ordinary.keep_next(Some(Voice), Some("recording"), true));
        assert!(ordinary.keep_next(Some(SelectionPolish), Some("selectionProcessing"), true));
        assert!(!ordinary.keep_next(Some(Voice), None, true));
        for _ in 0..5 {
            assert!(ordinary.keep_next(Some(SelectionVoiceEdit), None, false));
        }
        assert!(!ordinary.keep_next(Some(Voice), None, false));
        let mut ask = Retention::for_write(Qa, Some(5));
        assert!(ask.keep_next(Some(Voice), None, true));
        assert!(!ask.keep_next(Some(Qa), None, true));
        for _ in 0..5 {
            assert!(ask.keep_next(Some(Qa), None, false));
        }
        assert!(!ask.keep_next(Some(Qa), None, false));
    }
}
