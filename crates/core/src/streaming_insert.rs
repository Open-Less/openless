//! Pure policy and Unicode boundary rules for streaming insertion.

use crate::shared_types::ChineseScriptPreference;

pub const STREAMING_FLUSH_INTERVAL_MS: u64 = 12;

pub use crate::settings::resolve_macos_newline_mode;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StreamingInsertState {
    pub pending: String,
    pub typed_text: String,
    pub failed: Option<String>,
    accepted_chars: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FinalReconciliation {
    InsertFinal(String),
    WriteTail(String),
    CopyFallback(String),
    Complete,
}

impl StreamingInsertState {
    pub fn reconcile_final(&self, final_text: &str) -> FinalReconciliation {
        if self.failed.is_some() {
            return FinalReconciliation::CopyFallback(final_text.to_string());
        }
        if self.typed_text.is_empty() {
            return FinalReconciliation::InsertFinal(final_text.to_string());
        }
        match final_text.strip_prefix(&self.typed_text) {
            Some("") => FinalReconciliation::Complete,
            Some(tail) => FinalReconciliation::WriteTail(tail.to_string()),
            None => FinalReconciliation::CopyFallback(final_text.to_string()),
        }
    }

    pub fn push_delta(&mut self, offset: u64, delta: &str) {
        if self.failed.is_some() || delta.is_empty() {
            return;
        }
        if offset > self.accepted_chars {
            self.failed = Some(format!(
                "polish delta skipped from {} to {offset}",
                self.accepted_chars
            ));
            return;
        }
        let overlap = self.accepted_chars.saturating_sub(offset) as usize;
        let suffix = delta.chars().skip(overlap).collect::<String>();
        self.accepted_chars = self
            .accepted_chars
            .saturating_add(suffix.chars().count() as u64);
        self.pending.push_str(&suffix);
    }

    /// Keep trailing ASCII spaces with the next delta, so an SSE boundary
    /// cannot turn indentation into separate synthetic Space keystrokes.
    /// Final reconciliation writes any remaining suffix, even if it is all spaces.
    pub fn take_ready_prefix(&mut self) -> String {
        self.take_prefix_through(self.pending.len())
    }

    pub(crate) fn take_prefix_through(&mut self, stable_bytes: usize) -> String {
        let end = self.pending[..stable_bytes].trim_end_matches(' ').len();
        let suffix = self.pending.split_off(end);
        std::mem::replace(&mut self.pending, suffix)
    }

    /// Flushes pending text through the host inserter. A partial Unicode write
    /// is retained as a typed prefix and becomes an explicit fallback.
    pub fn flush<F>(&mut self, mut insert: F) -> Result<usize, String>
    where
        F: FnMut(&str) -> Result<usize, String>,
    {
        if self.failed.is_some() || self.pending.is_empty() {
            return Ok(0);
        }
        let delta = std::mem::take(&mut self.pending);
        let expected = delta.chars().count();
        match insert(&delta) {
            Ok(typed) if typed >= expected => {
                self.typed_text.push_str(&delta);
                Ok(expected)
            }
            Ok(typed) => {
                let appended = append_typed_prefix(&mut self.typed_text, &delta, typed);
                self.failed = Some(format!(
                    "host inserted only {appended}/{expected} characters"
                ));
                Ok(appended)
            }
            Err(error) => {
                self.failed = Some(error.clone());
                Err(error)
            }
        }
    }
}

pub fn apply_chinese_script_preference(text: &str, preference: ChineseScriptPreference) -> String {
    use ferrous_opencc::{config::BuiltinConfig, OpenCC};
    use std::sync::LazyLock;

    // The dictionaries are embedded in the executable. Share their immutable
    // conversion chains across deltas and sessions, with no load in Auto mode.
    fn load(config: BuiltinConfig) -> Option<OpenCC> {
        OpenCC::from_config(config)
            .inspect_err(|error| log::warn!("Cannot open embedded script dictionary: {error}"))
            .ok()
    }
    static T2S: LazyLock<Option<OpenCC>> = LazyLock::new(|| load(BuiltinConfig::T2s));
    static S2T: LazyLock<Option<OpenCC>> = LazyLock::new(|| load(BuiltinConfig::S2t));

    if text.is_ascii() {
        return text.to_owned();
    }
    let converter = match preference {
        ChineseScriptPreference::Simplified => &T2S,
        ChineseScriptPreference::Traditional => &S2T,
        ChineseScriptPreference::Auto => return text.to_owned(),
    };
    converter.as_ref().map_or_else(|| text.to_owned(), |cc| cc.convert(text))
}

pub fn append_typed_prefix(target: &mut String, delta: &str, typed_chars: usize) -> usize {
    let prefix: String = delta.chars().take(typed_chars).collect();
    let count = prefix.chars().count();
    target.push_str(&prefix);
    count
}

pub fn streaming_insert_eligible(
    enabled: bool,
    _translation_active: bool,
    traditional_script: bool,
    non_streaming_mode: bool,
) -> bool {
    // Translation providers now emit only target-language deltas, so they share
    // the same native insertion constraints as ordinary polishing.
    enabled && !traditional_script && !non_streaming_mode
}

#[cfg(test)]
mod tests {
    #[test]
    fn simultaneous_directions_keep_identifiers_and_never_change_auto_text() {
        use ChineseScriptPreference::*;
        std::thread::scope(|scope| {
            for _ in 0..3 {
                for (input, preference, expected) in [
                    ("輸入 foo_bar/src.ts", Simplified, "输入 foo_bar/src.ts"),
                    ("输入 foo_bar/src.ts", Traditional, "輸入 foo_bar/src.ts"),
                    ("輸入 foo_bar/src.ts", Auto, "輸入 foo_bar/src.ts"),
                ] {
                    scope.spawn(move || assert_eq!(
                        apply_chinese_script_preference(input, preference), expected
                    ));
                }
            }
        });
    }

    use super::*;
    use crate::shared_types::MacosNewlineMode;

    #[test]
    fn macos_auto_newline_uses_line_feed_only_for_known_terminals() {
        assert_eq!(
            resolve_macos_newline_mode(
                MacosNewlineMode::Auto,
                Some("Terminal (com.apple.Terminal)")
            ),
            MacosNewlineMode::LineFeed
        );
        assert_eq!(
            resolve_macos_newline_mode(MacosNewlineMode::Auto, Some("Chat")),
            MacosNewlineMode::ShiftReturn
        );
        assert_eq!(
            resolve_macos_newline_mode(MacosNewlineMode::Return, None),
            MacosNewlineMode::Return
        );
    }

    #[test]
    fn final_reconciliation_never_retypes_an_accepted_prefix() {
        let mut stream = StreamingInsertState::default();
        assert_eq!(
            stream.reconcile_final("你好"),
            FinalReconciliation::InsertFinal("你好".into())
        );

        stream.typed_text = "你".into();
        assert_eq!(
            stream.reconcile_final("你好"),
            FinalReconciliation::WriteTail("好".into())
        );
        assert_eq!(stream.reconcile_final("你"), FinalReconciliation::Complete);

        stream.typed_text = "旧".into();
        assert_eq!(
            stream.reconcile_final("新文本"),
            FinalReconciliation::CopyFallback("新文本".into())
        );
    }

    #[test]
    fn whitespace_split_across_deltas_stays_literal_and_final_tail_is_retained() {
        let mut state = StreamingInsertState::default();
        state.push_delta(0, "变更说明\n ");
        let first = state.take_ready_prefix();
        assert_eq!(first, "变更说明\n");
        state.typed_text.push_str(&first);
        state.push_delta(6, " ");
        assert!(state.take_ready_prefix().is_empty());
        state.push_delta(7, " (a) 保留  ");
        let second = state.take_ready_prefix();
        assert_eq!(second, "   (a) 保留");
        state.typed_text.push_str(&second);
        assert_eq!(state.pending, "  ");
        assert_eq!(
            state.reconcile_final("变更说明\n   (a) 保留  "),
            FinalReconciliation::WriteTail("  ".into())
        );
    }

    #[test]
    fn failed_stream_preserves_the_complete_final_for_fallback() {
        let stream = StreamingInsertState {
            typed_text: "已经".into(),
            failed: Some("partial write".into()),
            ..StreamingInsertState::default()
        };
        assert_eq!(
            stream.reconcile_final("已经完成"),
            FinalReconciliation::CopyFallback("已经完成".into())
        );
    }

    #[test]
    fn partial_unicode_write_is_explicit_and_prefix_safe() {
        let mut state = StreamingInsertState::default();
        state.push_delta(0, "你好🙂");
        let written = state.flush(|_| Ok(2)).unwrap();
        assert_eq!(written, 2);
        assert_eq!(state.typed_text, "你好");
        assert!(state.failed.is_some());
    }

    #[test]
    fn duplicate_and_out_of_order_deltas_are_not_typed_twice() {
        let mut state = StreamingInsertState::default();
        state.push_delta(0, "你好");
        state.push_delta(0, "你好");
        state.push_delta(3, "跳");
        assert_eq!(state.pending, "你好");
        assert!(state.failed.is_some());
    }

    #[test]
    fn policy_blocks_only_unsafe_modes() {
        assert!(streaming_insert_eligible(true, false, false, false));
        assert!(streaming_insert_eligible(true, true, false, false));
        assert!(!streaming_insert_eligible(true, false, true, false));
    }
}
