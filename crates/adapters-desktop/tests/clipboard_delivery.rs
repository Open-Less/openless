//! Controlled regression of the production clipboard-to-paste boundary, without OS I/O.

use openless_core::text_delivery::clipboard_delivery;
use openless_core::text_delivery::Permission;

use clipboard_delivery::{ClipboardDelivery, DispatchError};
use openless_core::shared_types::InsertStatus;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
struct Board {
    session: clipboard_delivery::ClipboardSession,
    text: Option<String>,
    revision: u64,
    dispatched: Vec<String>,
    consumed: Vec<String>,
}

struct Clipboard {
    board: Arc<Mutex<Board>>,
    at_consumption: Option<mpsc::Sender<()>>,
    allow_consumption: Option<mpsc::Receiver<()>>,
    during_consumption: Option<Box<dyn FnOnce() + Send>>,
    during_preparation: Option<Box<dyn FnOnce() + Send>>,
    dispatch_error: Option<DispatchError>,
    backup_error: bool,
}

impl Clipboard {
    fn new(board: &Arc<Mutex<Board>>) -> Self {
        Self {
            board: Arc::clone(board),
            at_consumption: None,
            allow_consumption: None,
            during_consumption: None,
            during_preparation: None,
            dispatch_error: None,
            backup_error: false,
        }
    }
}

impl ClipboardDelivery for Clipboard {
    fn session(&self) -> clipboard_delivery::ClipboardSession {
        self.board.lock().unwrap().session.clone()
    }
    fn text(&mut self) -> Result<Option<String>, String> {
        if self.backup_error {
            Err("clipboard occupied".into())
        } else {
            Ok(self.board.lock().unwrap().text.clone())
        }
    }

    fn write_text(
        &mut self,
        text: &str,
        expected: Option<u64>,
        _: openless_core::text_delivery::lease::WriteIntent,
    ) -> Result<bool, String> {
        if expected.is_some() && self.sequence() != expected {
            return Ok(false);
        }
        external_copy(&self.board, text);
        Ok(true)
    }

    fn sequence(&self) -> Option<u64> {
        Some(self.board.lock().unwrap().revision)
    }

    fn clear_if_revision(&mut self, expected: u64) -> Result<bool, String> {
        let mut board = self.board.lock().unwrap();
        if board.revision != expected {
            return Ok(false);
        }
        board.text = None;
        board.revision += 1;
        Ok(true)
    }

    fn prepare_paste(&mut self) {
        if let Some(action) = self.during_preparation.take() {
            action();
        }
    }

    fn paste(&mut self, current: impl FnOnce(&mut Self) -> bool) -> Result<(), DispatchError> {
        if matches!(self.dispatch_error, Some(DispatchError::NotSent)) {
            return Err(self.dispatch_error.take().unwrap());
        }
        if !current(self) {
            return Err(DispatchError::NotSent);
        }
        let mut board = self.board.lock().unwrap();
        let text = board.text.clone().unwrap_or_default();
        board.dispatched.push(text);
        match self.dispatch_error.take() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn wait_for_consumption(&mut self) {
        if let Some(sender) = self.at_consumption.take() {
            sender.send(()).unwrap();
        }
        if let Some(receiver) = self.allow_consumption.take() {
            receiver.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        {
            let mut board = self.board.lock().unwrap();
            let text = board.text.clone().unwrap_or_default();
            board.consumed.push(text);
        }
        if let Some(action) = self.during_consumption.take() {
            action();
        }
    }
}

fn external_copy(board: &Arc<Mutex<Board>>, text: &str) {
    let mut board = board.lock().unwrap();
    board.text = Some(text.into());
    board.revision += 1;
}

#[test]
fn selection_change_or_cancellation_during_modifier_release_prevents_dispatch() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let board = Arc::new(Mutex::new(Board::default()));
    external_copy(&board, "original");
    let mut clipboard = Clipboard::new(&board);
    let current = Arc::new(AtomicBool::new(true));
    let changed = current.clone();
    clipboard.during_preparation = Some(Box::new(move || changed.store(false, Ordering::Release)));
    let delivery = clipboard_delivery::paste(
        &mut clipboard,
        "dictation",
        true,
        clipboard_delivery::PasteMode::Guarded(None),
        || {
            if current.load(Ordering::Acquire) {
                Permission::Allowed
            } else {
                Permission::Moved
            }
        },
        None,
    );
    assert!(!matches!(
        delivery,
        clipboard_delivery::PasteResult::Sent | clipboard_delivery::PasteResult::Confirmed
    ));
    let board = board.lock().unwrap();
    assert!(board.dispatched.is_empty());
    assert_eq!(board.text.as_deref(), Some("original"));
}

#[test]
fn user_input_during_backup_prevents_both_clipboard_mutation_and_paste() {
    let board = Arc::new(Mutex::new(Board::default()));
    external_copy(&board, "keep me");
    let mut clipboard = Clipboard::new(&board);
    let mut checks = 0;
    let delivery = clipboard_delivery::paste(
        &mut clipboard,
        "dictation",
        true,
        clipboard_delivery::PasteMode::Guarded(None),
        || {
            checks += 1;
            if checks == 1 {
                Permission::Allowed
            } else {
                Permission::Moved
            }
        },
        None,
    );
    assert_eq!(delivery.status(), InsertStatus::NotRequested);
    assert!(!matches!(
        delivery,
        clipboard_delivery::PasteResult::Sent | clipboard_delivery::PasteResult::Confirmed
    ));
    let state = board.lock().unwrap();
    assert_eq!(state.text.as_deref(), Some("keep me"));
    assert_eq!(state.revision, 1);
    assert!(state.dispatched.is_empty());
}

#[test]
fn cancellation_after_write_restores_only_the_owned_revision() {
    for replacement in [None, Some("private"), Some("newer")] {
        let board = Arc::new(Mutex::new(Board::default()));
        external_copy(&board, "original");
        let mut clipboard = Clipboard::new(&board);
        let result = clipboard_delivery::paste(
            &mut clipboard,
            "private",
            true,
            clipboard_delivery::PasteMode::Guarded(None),
            || {
                if board.lock().unwrap().revision == 1 {
                    return Permission::Allowed;
                }
                if let Some(text) = replacement {
                    external_copy(&board, text);
                }
                Permission::Moved
            },
            None,
        );
        assert_eq!(result.status(), InsertStatus::NotRequested);
        assert!(!matches!(
            result,
            clipboard_delivery::PasteResult::Sent | clipboard_delivery::PasteResult::Confirmed
        ));
        let state = board.lock().unwrap();
        assert_eq!(state.revision, 3);
        assert_eq!(
            state.text.as_deref(),
            Some(replacement.unwrap_or("original"))
        );
        assert!(state.dispatched.is_empty() && state.consumed.is_empty());
    }
}

#[test]
fn unsent_rich_backup_is_restored_only_for_transient_writes() {
    use openless_core::text_delivery::lease::{ClipboardItem, ClipboardSnapshot};

    struct RichPaste {
        session: clipboard_delivery::ClipboardSession,
        revision: u64,
        original: Vec<ClipboardItem>,
        fail_restore: bool,
        attempts: usize,
    }

    impl ClipboardDelivery for RichPaste {
        fn session(&self) -> clipboard_delivery::ClipboardSession {
            self.session.clone()
        }
        fn requires_rollback_snapshot(&self) -> bool {
            true
        }
        fn verifies_write_natively(&self) -> bool {
            true
        }
        fn sequence(&self) -> Option<u64> {
            Some(self.revision)
        }
        fn text(&mut self) -> Result<Option<String>, String> {
            unreachable!()
        }
        fn backup_snapshot(&mut self) -> Result<(ClipboardSnapshot, Option<u64>), String> {
            Ok((
                ClipboardSnapshot::Items(self.original.clone().into()),
                self.sequence(),
            ))
        }
        fn write_text(
            &mut self,
            text: &str,
            expected: Option<u64>,
            _: openless_core::text_delivery::lease::WriteIntent,
        ) -> Result<bool, String> {
            if expected.is_some() && self.sequence() != expected {
                return Ok(false);
            }
            assert_eq!(text, "private");
            self.revision += 1;
            Ok(true)
        }
        fn restore_items(
            &mut self,
            items: &[ClipboardItem],
            expected: u64,
        ) -> Result<bool, String> {
            assert_eq!(expected, self.revision);
            assert_eq!(items, self.original.as_slice());
            if self.fail_restore {
                return Err("restore denied".into());
            }
            self.revision += 1;
            Ok(true)
        }
        fn paste(&mut self, current: impl FnOnce(&mut Self) -> bool) -> Result<(), DispatchError> {
            if !current(self) {
                return Err(DispatchError::NotSent);
            }
            self.attempts += 1;
            Err(DispatchError::NotSent)
        }
        fn wait_for_consumption(&mut self) {
            panic!("nothing was sent")
        }
    }

    for (restore, fail_restore) in [(true, false), (true, true), (false, false)] {
        for cancelled in [true, false] {
            let mut clipboard = RichPaste {
                session: Default::default(),
                revision: 1,
                fail_restore,
                original: vec![
                    ClipboardItem(vec![("html".into(), vec![1, 2])]),
                    ClipboardItem(vec![("image".into(), vec![3, 4])]),
                ],
                attempts: 0,
            };
            let mut checks = 0;
            let result = clipboard_delivery::paste(
                &mut clipboard,
                "private",
                restore,
                clipboard_delivery::PasteMode::Guarded(None),
                || {
                    checks += 1;
                    if !cancelled || checks < 3 {
                        Permission::Allowed
                    } else {
                        Permission::Moved
                    }
                },
                None,
            );
            assert!(!matches!(
                result,
                clipboard_delivery::PasteResult::Sent | clipboard_delivery::PasteResult::Confirmed
            ));
            assert_eq!(clipboard.attempts, usize::from(!cancelled));
            let restored = restore && !fail_restore;
            assert_eq!(clipboard.revision, if restored { 3 } else { 2 });
            assert_eq!(
                result.status(),
                if restored {
                    InsertStatus::NotRequested
                } else {
                    InsertStatus::CopiedFallback
                }
            );
        }
    }
}

#[test]
fn original_protection_and_explicit_copy_cannot_replace_a_pending_paste() {
    for restore in [false, true] {
        let board = Arc::new(Mutex::new(Board::default()));
        external_copy(&board, "user clipboard");
        let mut a = Clipboard::new(&board);
        let (prepared_tx, prepared_rx) = mpsc::channel();
        let (dispatch_tx, dispatch_rx) = mpsc::channel();
        let (at_consumption_tx, at_consumption_rx) = mpsc::channel();
        let (consume_tx, consume_rx) = mpsc::channel();
        a.at_consumption = Some(at_consumption_tx);
        a.allow_consumption = Some(consume_rx);
        let pending = Arc::clone(&board);
        let delivery = std::thread::spawn(move || {
            clipboard_delivery::paste(
                &mut a,
                "result A",
                restore,
                clipboard_delivery::PasteMode::Guarded(None),
                || {
                    if pending.lock().unwrap().revision == 2 {
                        prepared_tx.send(()).unwrap();
                        dispatch_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                    }
                    Permission::Allowed
                },
                None,
            )
            .status()
        });
        prepared_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let mut b = Clipboard::new(&board);
        let (started_tx, started_rx) = mpsc::channel();
        let (copied_tx, copied_rx) = mpsc::channel();
        let protection = std::thread::spawn(move || {
            started_tx.send(()).unwrap();
            // Both protect_original and explicit Copy use this production entry.
            clipboard_delivery::copy(
                &mut b,
                "  original B\n",
                clipboard_delivery::CopyMode::Explicit,
                || true,
            )
            .unwrap();
            copied_tx.send(()).unwrap();
        });
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let copied_before_dispatch = copied_rx.recv_timeout(Duration::from_millis(50)).is_ok();
        dispatch_tx.send(()).unwrap();
        at_consumption_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        let copied_before_consumption =
            copied_before_dispatch || copied_rx.recv_timeout(Duration::from_millis(50)).is_ok();
        consume_tx.send(()).unwrap();
        assert_eq!(delivery.join().unwrap(), InsertStatus::PasteSent);
        protection.join().unwrap();
        let board = board.lock().unwrap();
        // Before the fix this is ["  original B\n"], despite an unchanged target.
        assert_eq!(board.dispatched, ["result A"]);
        assert_eq!(board.consumed, ["result A"]);
        assert!(!copied_before_consumption);
        assert_eq!(board.text.as_deref(), Some("  original B\n"));
    }
}

#[test]
fn selection_success_restores_complete_original_and_next_borrow_never_restores_result_a() {
    let board = Arc::new(Mutex::new(Board::default()));
    let mut clipboard = Clipboard::new(&board);
    let original = format!(" \n{}\n  ", "original 中段 ".repeat(5000));
    let revision = clipboard_delivery::copy(
        &mut clipboard,
        &original,
        clipboard_delivery::CopyMode::Explicit,
        || true,
    )
    .unwrap();
    assert_eq!(
        clipboard_delivery::paste(
            &mut clipboard,
            "result A",
            true,
            clipboard_delivery::PasteMode::Guarded(revision),
            || Permission::Allowed,
            None
        )
        .status(),
        InsertStatus::PasteSent,
    );
    assert_eq!(
        board.lock().unwrap().text.as_deref(),
        Some(original.as_str())
    );
    assert_eq!(
        clipboard_delivery::paste(
            &mut clipboard,
            "result B",
            true,
            clipboard_delivery::PasteMode::Guarded(None),
            || Permission::Allowed,
            None
        )
        .status(),
        InsertStatus::PasteSent,
    );
    let board = board.lock().unwrap();
    assert_eq!(board.dispatched, ["result A", "result B"]);
    assert_eq!(board.consumed, ["result A", "result B"]);
    assert_eq!(board.text.as_deref(), Some(original.as_str()));
}

#[test]
fn external_copy_during_validation_prevents_dispatch_even_with_identical_text() {
    let board = Arc::new(Mutex::new(Board::default()));
    external_copy(&board, "original");
    let mut clipboard = Clipboard::new(&board);
    let status = clipboard_delivery::paste(
        &mut clipboard,
        "result A",
        true,
        clipboard_delivery::PasteMode::Guarded(None),
        || {
            if board.lock().unwrap().revision == 2 {
                external_copy(&board, "result A");
            }
            Permission::Allowed
        },
        None,
    )
    .status();
    assert_eq!(status, InsertStatus::NotRequested);
    let board = board.lock().unwrap();
    assert!(board.dispatched.is_empty());
    assert_eq!(board.text.as_deref(), Some("result A"));
    assert_eq!(board.revision, 3);
}

#[test]
fn external_copy_during_consumption_beats_restore_and_conditional_result_fallback() {
    for new_copy in [Some("new user copy"), Some("result A"), None] {
        let board = Arc::new(Mutex::new(Board::default()));
        let mut clipboard = Clipboard::new(&board);
        let revision = clipboard_delivery::copy(
            &mut clipboard,
            "original",
            clipboard_delivery::CopyMode::Explicit,
            || true,
        )
        .unwrap();
        let external = Arc::clone(&board);
        clipboard.during_consumption = Some(Box::new(move || {
            let mut board = external.lock().unwrap();
            // None models a newly copied image with no text format.
            board.text = new_copy.map(str::to_string);
            board.revision += 1;
        }));
        assert_eq!(
            clipboard_delivery::paste(
                &mut clipboard,
                "result A",
                true,
                clipboard_delivery::PasteMode::Guarded(revision),
                || Permission::Allowed,
                None
            )
            .status(),
            InsertStatus::PasteSent,
        );
        assert!(!clipboard_delivery::copy(
            &mut clipboard,
            "late fallback",
            clipboard_delivery::CopyMode::IfCurrent(revision),
            || true
        )
        .map(|revision| revision.is_some())
        .unwrap());
        let board = board.lock().unwrap();
        assert_eq!(board.dispatched, ["result A"]);
        assert_eq!(board.consumed, ["result A"]);
        assert_eq!(board.text.as_deref(), new_copy);
        assert_eq!(board.revision, 3);
    }
}

#[test]
fn newer_copy_before_selection_delivery_is_neither_borrowed_nor_replaced_by_fallback() {
    let board = Arc::new(Mutex::new(Board::default()));
    let mut clipboard = Clipboard::new(&board);
    let revision = clipboard_delivery::copy(
        &mut clipboard,
        "original",
        clipboard_delivery::CopyMode::Explicit,
        || true,
    )
    .unwrap();
    external_copy(&board, "original");
    assert_eq!(
        clipboard_delivery::paste(
            &mut clipboard,
            "result",
            true,
            clipboard_delivery::PasteMode::Guarded(revision),
            || Permission::Allowed,
            None
        )
        .status(),
        InsertStatus::NotRequested,
    );
    assert!(!clipboard_delivery::copy(
        &mut clipboard,
        "result",
        clipboard_delivery::CopyMode::IfCurrent(revision),
        || true
    )
    .map(|revision| revision.is_some())
    .unwrap());
    let board = board.lock().unwrap();
    assert!(board.dispatched.is_empty());
    assert_eq!(board.text.as_deref(), Some("original"));
    assert_eq!(board.revision, 2);
}

#[test]
fn unsent_transient_write_rolls_back_immediately_and_uncertain_dispatch_waits_once() {
    for uncertain in [false, true] {
        let board = Arc::new(Mutex::new(Board::default()));
        let mut clipboard = Clipboard::new(&board);
        let revision = clipboard_delivery::copy(
            &mut clipboard,
            "original",
            clipboard_delivery::CopyMode::Explicit,
            || true,
        )
        .unwrap();
        clipboard.dispatch_error = Some(if uncertain {
            DispatchError::OutcomeUnknown
        } else {
            DispatchError::NotSent
        });
        let status = clipboard_delivery::paste(
            &mut clipboard,
            "result",
            true,
            clipboard_delivery::PasteMode::Guarded(revision),
            || Permission::Allowed,
            None,
        )
        .status();
        let board = board.lock().unwrap();
        if uncertain {
            assert_eq!(status, InsertStatus::PasteSent);
            assert_eq!(board.dispatched, ["result"]);
            assert_eq!(board.consumed, ["result"]);
            assert_eq!(board.text.as_deref(), Some("original"));
        } else {
            assert_eq!(status, InsertStatus::NotRequested);
            assert!(board.dispatched.is_empty());
            assert!(board.consumed.is_empty());
            assert_eq!(board.text.as_deref(), Some("original"));
        }
    }
}

#[test]
fn waiting_workflow_rechecks_cancellation_and_original_target_before_any_write() {
    for changed in ["control", "position", "original text", "cancelled"] {
        let board = Arc::new(Mutex::new(Board::default()));
        external_copy(&board, "original");
        let session = Clipboard::new(&board).session();
        let gate = session.lock();
        assert!(Clipboard::new(&board).session().try_lock().is_none());
        let captured = (7u64, (5u64, 8u64), " original ".to_string());
        let current = Arc::new(Mutex::new((captured.clone(), false)));
        let check = Arc::clone(&current);
        let mut clipboard = Clipboard::new(&board);
        let (started_tx, started_rx) = mpsc::channel();
        let waiting = std::thread::spawn(move || {
            started_tx.send(()).unwrap();
            // Controlled target adapter: the native caller supplies the same four checks.
            clipboard_delivery::paste(
                &mut clipboard,
                "result",
                true,
                clipboard_delivery::PasteMode::Guarded(Some(1)),
                || {
                    let current = check.lock().unwrap();
                    if !current.1 && current.0 == captured {
                        Permission::Allowed
                    } else {
                        Permission::Moved
                    }
                },
                None,
            )
            .status()
        });
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        {
            let mut current = current.lock().unwrap();
            match changed {
                "control" => current.0 .0 += 1,
                "position" => current.0 .1 .0 += 1,
                "original text" => current.0 .2 = " modified ".into(),
                "cancelled" => current.1 = true,
                _ => unreachable!(),
            }
        }
        drop(gate);
        assert_eq!(waiting.join().unwrap(), InsertStatus::NotRequested);
        assert_eq!(board.lock().unwrap().revision, 1);
        assert!(board.lock().unwrap().dispatched.is_empty());
        let mut next = Clipboard::new(&board);
        if changed == "cancelled" {
            assert!(clipboard_delivery::copy(
                &mut next,
                "cancelled original",
                clipboard_delivery::CopyMode::Explicit,
                || false
            )
            .is_err());
            assert!(!clipboard_delivery::copy(
                &mut next,
                "cancelled fallback",
                clipboard_delivery::CopyMode::IfCurrent(Some(1)),
                || false
            )
            .map(|revision| revision.is_some())
            .unwrap());
        }
        assert_eq!(
            clipboard_delivery::paste(
                &mut next,
                "next result",
                true,
                clipboard_delivery::PasteMode::Guarded(Some(1)),
                || Permission::Allowed,
                None
            )
            .status(),
            InsertStatus::PasteSent,
        );
    }
}

#[test]
fn backup_error_releases_delivery_gate_without_writing_and_next_copy_works() {
    let board = Arc::new(Mutex::new(Board::default()));
    external_copy(&board, "original");
    let mut clipboard = Clipboard::new(&board);
    clipboard.backup_error = true;
    assert_eq!(
        clipboard_delivery::paste(
            &mut clipboard,
            "result",
            true,
            clipboard_delivery::PasteMode::Guarded(Some(1)),
            || Permission::Allowed,
            None
        )
        .status(),
        InsertStatus::Failed,
    );
    assert_eq!(board.lock().unwrap().revision, 1);
    assert!(board.lock().unwrap().dispatched.is_empty());
    clipboard.backup_error = false;
    clipboard.backup_error = false;
    clipboard_delivery::copy(
        &mut clipboard,
        "next explicit copy",
        clipboard_delivery::CopyMode::Explicit,
        || true,
    )
    .unwrap();
    assert_eq!(
        board.lock().unwrap().text.as_deref(),
        Some("next explicit copy")
    );
}

#[test]
fn explicit_receipt_preserves_unconfirmed_result_and_new_copy_wins() {
    for confirmed in [false, true] {
        let board = Arc::new(Mutex::new(Board::default()));
        external_copy(&board, "old clipboard");
        let mut clipboard = Clipboard::new(&board);
        let result = clipboard_delivery::paste(
            &mut clipboard,
            "完整 result\n尾",
            true,
            clipboard_delivery::PasteMode::Guarded(None),
            || Permission::Allowed,
            Some(&mut || confirmed),
        )
        .status();
        assert_eq!(
            result,
            if confirmed {
                InsertStatus::Inserted
            } else {
                InsertStatus::PasteSent
            }
        );
        assert_eq!(
            board.lock().unwrap().text.as_deref(),
            Some(if confirmed {
                "old clipboard"
            } else {
                "完整 result\n尾"
            })
        );
        clipboard_delivery::copy(
            &mut clipboard,
            "manual fallback",
            clipboard_delivery::CopyMode::Explicit,
            || true,
        )
        .unwrap();
        assert_eq!(
            board.lock().unwrap().text.as_deref(),
            Some("manual fallback")
        );
        clipboard_delivery::copy(
            &mut clipboard,
            "user new copy",
            clipboard_delivery::CopyMode::Explicit,
            || true,
        )
        .unwrap();
        assert_eq!(board.lock().unwrap().text.as_deref(), Some("user new copy"));
    }
}

#[test]
fn a_successful_set_without_retained_text_is_not_a_copy_receipt() {
    struct Lost(clipboard_delivery::ClipboardSession);
    impl ClipboardDelivery for Lost {
        fn session(&self) -> clipboard_delivery::ClipboardSession {
            self.0.clone()
        }
        fn text(&mut self) -> Result<Option<String>, String> {
            Ok(Some("old".into()))
        }
        fn write_text(
            &mut self,
            _: &str,
            expected: Option<u64>,
            _: openless_core::text_delivery::lease::WriteIntent,
        ) -> Result<bool, String> {
            if expected.is_some() && self.sequence() != expected {
                return Ok(false);
            }
            Ok(true)
        }
        fn sequence(&self) -> Option<u64> {
            Some(1)
        }
        fn paste(&mut self, current: impl FnOnce(&mut Self) -> bool) -> Result<(), DispatchError> {
            if !current(self) {
                return Err(DispatchError::NotSent);
            }
            panic!("copy never pastes")
        }
        fn wait_for_consumption(&mut self) {
            panic!("copy never dispatches")
        }
    }
    assert!(clipboard_delivery::copy(
        &mut Lost(Default::default()),
        "complete result",
        clipboard_delivery::CopyMode::Explicit,
        || true
    )
    .is_err());
}

#[test]
fn stable_ordinary_paste_restores_on_dispatch_without_requiring_a_receipt() {
    for restore in [false, true] {
        let board = Arc::new(Mutex::new(Board::default()));
        external_copy(&board, "old clipboard");
        let mut clipboard = Clipboard::new(&board);
        assert_eq!(
            clipboard_delivery::paste(
                &mut clipboard,
                "完整 result\n尾",
                restore,
                clipboard_delivery::PasteMode::Guarded(None),
                || Permission::Allowed,
                None
            )
            .status(),
            InsertStatus::PasteSent
        );
        let board = board.lock().unwrap();
        assert_eq!(board.dispatched, ["完整 result\n尾"]);
        assert_eq!(board.consumed, ["完整 result\n尾"]);
        assert_eq!(
            board.text.as_deref(),
            Some(if restore {
                "old clipboard"
            } else {
                "完整 result\n尾"
            })
        );
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum RichState {
    Empty,
    Text(String),
    NonText,
}

type BackupHook = Box<dyn FnOnce(&mut RichBoard) + Send>;

struct RichBoard {
    session: clipboard_delivery::ClipboardSession,
    state: RichState,
    revision: Option<u64>,
    backup_calls: usize,
    text_reads: usize,
    text_writes: usize,
    clears: usize,
    intents: Vec<openless_core::text_delivery::lease::WriteIntent>,
    dispatched: Vec<String>,
    backup_error: bool,
    on_backup: Option<BackupHook>,
    crlf_normalize_on_write: bool,
}

impl Default for RichBoard {
    fn default() -> Self {
        Self {
            session: Default::default(),
            state: RichState::Empty,
            revision: Some(1),
            backup_calls: 0,
            text_reads: 0,
            text_writes: 0,
            clears: 0,
            intents: Vec::new(),
            dispatched: Vec::new(),
            backup_error: false,
            on_backup: None,
            crlf_normalize_on_write: false,
        }
    }
}

struct RichClipboard {
    destructive: bool,
    board: Arc<Mutex<RichBoard>>,
    native_verified: bool,
    receipt: Option<u64>,
    coordinator: Option<Arc<openless_core::text_delivery::lease::LeaseCoordinator>>,
    lease_window: Duration,
    synchronous_waits: usize,
}

struct RichLeaseBackend(Arc<Mutex<RichBoard>>);

impl openless_core::text_delivery::lease::LeaseBackend for RichLeaseBackend {
    fn current_revision(&self) -> Option<u64> {
        self.0.lock().unwrap().revision
    }

    fn restore_if_revision(
        &self,
        snapshot: &openless_core::text_delivery::lease::ClipboardSnapshot,
        expected: u64,
    ) -> Result<bool, String> {
        use openless_core::text_delivery::lease::{ClipboardSnapshot, WriteIntent};
        let mut board = self.0.lock().unwrap();
        if board.revision != Some(expected) {
            return Ok(false);
        }
        match snapshot {
            ClipboardSnapshot::Text(text) => {
                board.state = RichState::Text(text.clone());
                board.revision = Some(expected + 1);
                board.text_writes += 1;
                board.intents.push(WriteIntent::Restore);
                Ok(true)
            }
            ClipboardSnapshot::Empty => {
                board.state = RichState::Empty;
                board.revision = Some(expected + 1);
                board.clears += 1;
                Ok(true)
            }
            ClipboardSnapshot::NonText | ClipboardSnapshot::Items(_) => Ok(false),
        }
    }
}

impl RichClipboard {
    fn new(board: &Arc<Mutex<RichBoard>>, native_verified: bool) -> Self {
        Self {
            board: Arc::clone(board),
            destructive: false,
            native_verified,
            receipt: None,
            coordinator: None,
            lease_window: Duration::from_millis(60),
            synchronous_waits: 0,
        }
    }

    fn with_coordinator(
        board: &Arc<Mutex<RichBoard>>,
        coordinator: &Arc<openless_core::text_delivery::lease::LeaseCoordinator>,
        lease_window: Duration,
    ) -> Self {
        Self {
            board: Arc::clone(board),
            destructive: false,
            native_verified: true,
            receipt: None,
            coordinator: Some(Arc::clone(coordinator)),
            lease_window,
            synchronous_waits: 0,
        }
    }
}

impl ClipboardDelivery for RichClipboard {
    fn requires_rollback_snapshot(&self) -> bool {
        self.destructive
    }
    fn text(&mut self) -> Result<Option<String>, String> {
        let mut board = self.board.lock().unwrap();
        board.text_reads += 1;
        match &board.state {
            RichState::Text(text) => Ok(Some(text.clone())),
            RichState::Empty | RichState::NonText => Ok(None),
        }
    }

    fn backup_snapshot(
        &mut self,
    ) -> Result<
        (
            openless_core::text_delivery::lease::ClipboardSnapshot,
            Option<u64>,
        ),
        String,
    > {
        use openless_core::text_delivery::lease::ClipboardSnapshot;
        let mut board = self.board.lock().unwrap();
        board.backup_calls += 1;
        if board.backup_error {
            return Err("clipboard occupied".into());
        }
        let rev = board.revision;
        let snap = match &board.state {
            RichState::Empty => ClipboardSnapshot::Empty,
            RichState::Text(text) => ClipboardSnapshot::Text(text.clone()),
            RichState::NonText => ClipboardSnapshot::NonText,
        };
        if let Some(hook) = board.on_backup.take() {
            hook(&mut board);
        }
        Ok((snap, rev))
    }

    fn write_text(
        &mut self,
        text: &str,
        expected: Option<u64>,
        intent: openless_core::text_delivery::lease::WriteIntent,
    ) -> Result<bool, String> {
        let mut board = self.board.lock().unwrap();
        if let Some(exp) = expected {
            if board.revision != Some(exp) {
                return Ok(false);
            }
        }
        let stored = if board.crlf_normalize_on_write {
            text.replace("\r\n", "\n").replace('\n', "\r\n")
        } else {
            text.to_string()
        };
        board.state = RichState::Text(stored);
        board.text_writes += 1;
        board.intents.push(intent);
        board.revision = board.revision.map(|rev| rev + 1);
        self.receipt = board.revision;
        Ok(true)
    }

    fn clear_if_revision(&mut self, exp: u64) -> Result<bool, String> {
        let mut board = self.board.lock().unwrap();
        if board.revision != Some(exp) {
            return Ok(false);
        }
        board.state = RichState::Empty;
        board.clears += 1;
        board.revision = Some(exp + 1);
        self.receipt = board.revision;
        Ok(true)
    }

    fn verifies_write_natively(&self) -> bool {
        self.native_verified
    }

    fn sequence(&self) -> Option<u64> {
        self.board.lock().unwrap().revision
    }

    fn owned_sequence(&self) -> Option<u64> {
        self.receipt
    }

    fn owns_write(&mut self, receipt: Option<u64>) -> bool {
        receipt.is_some() && self.receipt == receipt && self.sequence() == receipt
    }

    fn paste(&mut self, current: impl FnOnce(&mut Self) -> bool) -> Result<(), DispatchError> {
        if !current(self) {
            return Err(DispatchError::NotSent);
        }
        let mut board = self.board.lock().unwrap();
        if let RichState::Text(text) = &board.state {
            let text = text.clone();
            board.dispatched.push(text);
        }
        Ok(())
    }

    fn wait_for_consumption(&mut self) {
        self.synchronous_waits += 1;
    }

    fn session(&self) -> clipboard_delivery::ClipboardSession {
        match &self.coordinator {
            Some(coordinator) => {
                clipboard_delivery::ClipboardSession::Deferred(coordinator.clone())
            }
            None => self.board.lock().unwrap().session.clone(),
        }
    }

    fn handoff_deferred_lease(
        &mut self,
        mut lease: openless_core::text_delivery::lease::DeferredPasteLease,
    ) -> bool {
        if self.destructive {
            assert!(lease.restore.is_none());
        }
        let Some(coord) = &self.coordinator else {
            return false;
        };
        lease.window = self.lease_window;
        coord.register(lease)
    }
}

#[test]
fn no_restore_paste_and_explicit_copy_skip_backup_and_avoid_redundant_reads() {
    use openless_core::text_delivery::lease::WriteIntent;
    let board = Arc::new(Mutex::new(RichBoard {
        state: RichState::NonText,
        backup_error: true,
        ..Default::default()
    }));
    let mut clipboard = RichClipboard::new(&board, true);
    assert_eq!(
        clipboard_delivery::paste(
            &mut clipboard,
            "direct paste",
            false,
            clipboard_delivery::PasteMode::Guarded(None),
            || Permission::Allowed,
            None
        )
        .status(),
        InsertStatus::PasteSent
    );
    {
        let guard = board.lock().unwrap();
        assert_eq!(guard.backup_calls, 0);
        assert_eq!(guard.text_reads, 0);
        assert_eq!(guard.text_writes, 1);
        assert_eq!(guard.dispatched, ["direct paste"]);
        assert_eq!(guard.intents, [WriteIntent::Explicit]);
    }

    let rev = clipboard_delivery::copy(
        &mut clipboard,
        "explicit copy",
        clipboard_delivery::CopyMode::Explicit,
        || true,
    )
    .unwrap();
    assert_eq!(rev, Some(3));
    let guard = board.lock().unwrap();
    assert_eq!(guard.backup_calls, 0);
    assert_eq!(guard.text_reads, 0);
    assert_eq!(guard.text_writes, 2);
}

#[test]
fn non_text_clipboard_is_preserved_on_restore_paste_while_explicit_copy_is_allowed() {
    let board = Arc::new(Mutex::new(RichBoard {
        state: RichState::NonText,
        ..Default::default()
    }));
    let mut clipboard = RichClipboard::new(&board, true);
    assert_eq!(
        clipboard_delivery::paste(
            &mut clipboard,
            "temp paste",
            true,
            clipboard_delivery::PasteMode::Guarded(None),
            || Permission::Allowed,
            None
        )
        .status(),
        InsertStatus::Failed
    );
    {
        let guard = board.lock().unwrap();
        assert_eq!(guard.state, RichState::NonText);
        assert_eq!(guard.revision, Some(1));
        assert_eq!(guard.text_writes, 0);
        assert!(guard.dispatched.is_empty());
    }
    assert!(clipboard_delivery::copy(
        &mut clipboard,
        "manual copy",
        clipboard_delivery::CopyMode::Explicit,
        || true
    )
    .is_ok());
    assert_eq!(
        board.lock().unwrap().state,
        RichState::Text("manual copy".into())
    );
}

#[test]
fn empty_clipboard_restores_by_clearing_instead_of_writing_empty_string() {
    let board = Arc::new(Mutex::new(RichBoard {
        state: RichState::Empty,
        ..Default::default()
    }));
    let mut clipboard = RichClipboard::new(&board, true);
    assert_eq!(
        clipboard_delivery::paste(
            &mut clipboard,
            "pasted",
            true,
            clipboard_delivery::PasteMode::Guarded(None),
            || Permission::Allowed,
            None
        )
        .status(),
        InsertStatus::PasteSent
    );
    let guard = board.lock().unwrap();
    assert_eq!(guard.state, RichState::Empty);
    assert_eq!(guard.text_writes, 1);
    assert_eq!(guard.clears, 1);
    assert_eq!(guard.dispatched, ["pasted"]);
}

#[test]
fn none_revision_refuses_blind_writes_and_user_copy_after_backup_aborts_cleanly() {
    let no_rev_board = Arc::new(Mutex::new(RichBoard {
        state: RichState::Text("user".into()),
        revision: None,
        ..Default::default()
    }));
    let mut no_rev = RichClipboard::new(&no_rev_board, true);
    assert_eq!(
        clipboard_delivery::paste(
            &mut no_rev,
            "paste",
            true,
            clipboard_delivery::PasteMode::Guarded(None),
            || Permission::Allowed,
            None
        )
        .status(),
        InsertStatus::Failed
    );
    assert!(!clipboard_delivery::copy(
        &mut no_rev,
        "fallback",
        clipboard_delivery::CopyMode::IfCurrent(None),
        || true
    )
    .map(|revision| revision.is_some())
    .unwrap());
    assert_eq!(
        clipboard_delivery::copy(
            &mut no_rev,
            "blind",
            clipboard_delivery::CopyMode::Recovery(None),
            || true
        )
        .unwrap_err(),
        "insert_clipboard_protected"
    );
    assert_eq!(no_rev_board.lock().unwrap().text_writes, 0);

    // User changes clipboard right between backup and write while expected == None.
    let race_board = Arc::new(Mutex::new(RichBoard {
        state: RichState::Text("old".into()),
        revision: Some(5),
        on_backup: Some(Box::new(|board| {
            board.state = RichState::Text("fresh user copy".into());
            board.revision = Some(6);
        })),
        ..Default::default()
    }));
    let mut race = RichClipboard::new(&race_board, true);
    assert_eq!(
        clipboard_delivery::paste(
            &mut race,
            "paste",
            true,
            clipboard_delivery::PasteMode::Guarded(None),
            || Permission::Allowed,
            None
        )
        .status(),
        InsertStatus::NotRequested
    );
    let guard = race_board.lock().unwrap();
    assert_eq!(guard.state, RichState::Text("fresh user copy".into()));
    assert_eq!(guard.revision, Some(6));
    assert!(guard.dispatched.is_empty());
}

#[test]
fn windows_crlf_normalization_on_readback_does_not_fail_retention_or_ownership() {
    use openless_core::text_delivery::lease::same_clipboard_text;
    assert!(same_clipboard_text("a\nb\nc", "a\r\nb\r\nc"));
    assert!(same_clipboard_text("a\r\nb", "a\nb"));
    assert!(!same_clipboard_text("a\rb", "a\nb"));
    assert!(!same_clipboard_text("a\n\nb", "a\nb"));

    let board = Arc::new(Mutex::new(RichBoard {
        state: RichState::Text("orig\nline".into()),
        crlf_normalize_on_write: true,
        ..Default::default()
    }));
    let mut clipboard = RichClipboard::new(&board, false);
    assert!(clipboard_delivery::copy(
        &mut clipboard,
        "line1\nline2",
        clipboard_delivery::CopyMode::Explicit,
        || true
    )
    .is_ok());
    assert_eq!(
        clipboard_delivery::paste(
            &mut clipboard,
            "paste1\npaste2",
            true,
            clipboard_delivery::PasteMode::Guarded(None),
            || Permission::Allowed,
            None
        )
        .status(),
        InsertStatus::PasteSent
    );
    assert_eq!(
        board.lock().unwrap().state,
        RichState::Text("line1\r\nline2".into())
    );
}

#[test]
fn short_dictation_returns_before_the_paste_window_and_capture_preserves_the_original() {
    use openless_core::text_delivery::lease::{LeaseCoordinator, DEFAULT_CONSUMPTION_WINDOW};

    for text in ["cargo test", "检查当前分支", "fix 这段 Rust 代码"] {
        let board = Arc::new(Mutex::new(RichBoard {
            state: RichState::Text("previous".into()),
            ..Default::default()
        }));
        let coordinator = LeaseCoordinator::new(Arc::new(RichLeaseBackend(Arc::clone(&board))));
        let mut clipboard =
            RichClipboard::with_coordinator(&board, &coordinator, DEFAULT_CONSUMPTION_WINDOW);
        let result = clipboard_delivery::paste(
            &mut clipboard,
            text,
            true,
            clipboard_delivery::PasteMode::Guarded(None),
            || Permission::Allowed,
            None,
        );
        assert_eq!(result.status(), InsertStatus::PasteSent);
        assert_eq!(result, clipboard_delivery::PasteResult::Sent);
        assert_eq!(clipboard.synchronous_waits, 0);
        assert!(coordinator.has_active_consuming_lease());
        assert_eq!(board.lock().unwrap().dispatched, [text]);
        {
            // A subsequent selection still needs the original clipboard, even
            // if the background restore has not acquired the lock yet.
            let session = clipboard.session();
            let _capture = session.capture();
            assert_eq!(
                board.lock().unwrap().state,
                RichState::Text("previous".into())
            );
        }
        coordinator.flush_on_exit();
    }
}

#[test]
fn deferred_lease_releases_session_lock_protects_consumption_chains_and_flushes_on_exit() {
    use openless_core::text_delivery::lease::LeaseCoordinator;

    // 1. Releases global lock immediately while protecting consumption against competing copy.
    let board = Arc::new(Mutex::new(RichBoard {
        state: RichState::Text("original".into()),
        ..Default::default()
    }));
    let coordinator = LeaseCoordinator::with_poll_slice(
        Arc::new(RichLeaseBackend(Arc::clone(&board))),
        Duration::from_millis(5),
    );
    let window = Duration::from_millis(160);
    let mut a = RichClipboard::with_coordinator(&board, &coordinator, window);
    let started = std::time::Instant::now();
    assert_eq!(
        clipboard_delivery::paste(
            &mut a,
            "result A",
            true,
            clipboard_delivery::PasteMode::Guarded(None),
            || Permission::Allowed,
            None
        )
        .status(),
        InsertStatus::PasteSent
    );
    {
        let session = clipboard_delivery::ClipboardSession::Deferred(coordinator.clone());
        let _non_clipboard_op = session.lock();
        assert!(
            coordinator.has_active_consuming_lease(),
            "session delivery lock must be acquirable while the consumption window is still active"
        );
    }

    // Competing explicit copy waits for Paste A's consumption window, then cancels restore.
    let mut b = RichClipboard::with_coordinator(&board, &coordinator, window);
    clipboard_delivery::copy(
        &mut b,
        "explicit B",
        clipboard_delivery::CopyMode::Explicit,
        || true,
    )
    .unwrap();
    assert!(
        started.elapsed() >= Duration::from_millis(120),
        "explicit copy must respect in-flight paste consumption window"
    );
    std::thread::sleep(Duration::from_millis(40));
    assert_eq!(
        board.lock().unwrap().state,
        RichState::Text("explicit B".into())
    );

    // 2. Chained second temporary paste inherits true original (never restores "result 1").
    let mut c1 = RichClipboard::with_coordinator(&board, &coordinator, Duration::from_millis(40));
    assert_eq!(
        clipboard_delivery::paste(
            &mut c1,
            "result 1",
            true,
            clipboard_delivery::PasteMode::Guarded(None),
            || Permission::Allowed,
            None
        )
        .status(),
        InsertStatus::PasteSent
    );
    let mut c2 = RichClipboard::with_coordinator(&board, &coordinator, Duration::from_millis(40));
    assert_eq!(
        clipboard_delivery::paste(
            &mut c2,
            "result 2",
            true,
            clipboard_delivery::PasteMode::Guarded(None),
            || Permission::Allowed,
            None
        )
        .status(),
        InsertStatus::PasteSent
    );
    coordinator.flush_on_exit();
    assert_eq!(
        board.lock().unwrap().state,
        RichState::Text("explicit B".into())
    );
}

#[test]
fn late_confirmation_does_not_clear_a_newer_restore() {
    use openless_core::text_delivery::lease::LeaseCoordinator;

    let board = Arc::new(Mutex::new(RichBoard::default()));
    let leases = LeaseCoordinator::with_poll_slice(
        Arc::new(RichLeaseBackend(Arc::clone(&board))),
        Duration::from_millis(5),
    );
    let mut first = RichClipboard::with_coordinator(&board, &leases, Duration::ZERO);
    let mut second = RichClipboard::with_coordinator(&board, &leases, Duration::from_millis(70));
    let result = clipboard_delivery::paste(
        &mut first,
        "confirmed",
        false,
        clipboard_delivery::PasteMode::Guarded(None),
        || Permission::Allowed,
        Some(&mut || {
            assert_eq!(
                clipboard_delivery::paste(
                    &mut second,
                    "temporary",
                    true,
                    clipboard_delivery::PasteMode::Guarded(None),
                    || Permission::Allowed,
                    None
                )
                .status(),
                InsertStatus::PasteSent
            );
            true
        }),
    )
    .status();
    assert_eq!(result, InsertStatus::Inserted);
    leases.flush_on_exit();
    assert_eq!(
        board.lock().unwrap().state,
        RichState::Text("confirmed".into())
    );
}

#[test]
fn deferred_lease_external_copy_aborts_wait_early_and_exit_flush_restores_empty_board() {
    use openless_core::text_delivery::lease::LeaseCoordinator;

    // External user copy during a long consumption window unblocks immediately & wins over restore.
    let board = Arc::new(Mutex::new(RichBoard {
        state: RichState::Text("before".into()),
        ..Default::default()
    }));
    let coordinator = LeaseCoordinator::with_poll_slice(
        Arc::new(RichLeaseBackend(Arc::clone(&board))),
        Duration::from_millis(5),
    );
    let mut a = RichClipboard::with_coordinator(&board, &coordinator, Duration::from_millis(400));
    assert_eq!(
        clipboard_delivery::paste(
            &mut a,
            "pasted",
            true,
            clipboard_delivery::PasteMode::Guarded(None),
            || Permission::Allowed,
            None
        )
        .status(),
        InsertStatus::PasteSent
    );
    {
        let mut guard = board.lock().unwrap();
        guard.state = RichState::Text("external user copy".into());
        guard.revision = guard.revision.map(|r| r + 1);
    }
    let started = std::time::Instant::now();
    coordinator.flush_on_exit();
    assert!(started.elapsed() < Duration::from_millis(150));
    assert_eq!(
        board.lock().unwrap().state,
        RichState::Text("external user copy".into())
    );

    // Exit flush on an originally empty clipboard restores it to genuinely Empty.
    let empty_board = Arc::new(Mutex::new(RichBoard {
        state: RichState::Empty,
        ..Default::default()
    }));
    let empty_coord = LeaseCoordinator::with_poll_slice(
        Arc::new(RichLeaseBackend(Arc::clone(&empty_board))),
        Duration::from_millis(5),
    );
    let mut c =
        RichClipboard::with_coordinator(&empty_board, &empty_coord, Duration::from_millis(30));
    assert_eq!(
        clipboard_delivery::paste(
            &mut c,
            "temporary",
            true,
            clipboard_delivery::PasteMode::Guarded(None),
            || Permission::Allowed,
            None
        )
        .status(),
        InsertStatus::PasteSent
    );
    empty_coord.flush_on_exit();
    let guard = empty_board.lock().unwrap();
    assert_eq!(guard.state, RichState::Empty);
    assert_eq!(guard.clears, 1);
}

#[test]
fn dispatch_receipt_distinguishes_confirmed_paste_from_uncertain_or_fallback() {
    // 1. Confirmed Ok(()) paste -> PasteSent.
    let board = Arc::new(Mutex::new(Board::default()));
    let mut ok_clip = Clipboard::new(&board);
    let ok = clipboard_delivery::paste(
        &mut ok_clip,
        "hello",
        false,
        clipboard_delivery::PasteMode::Guarded(None),
        || Permission::Allowed,
        None,
    );
    assert_eq!(ok.status(), InsertStatus::PasteSent);
    assert_eq!(ok, clipboard_delivery::PasteResult::Sent);

    // 2. DispatchError::OutcomeUnknown -> PasteSent.
    let board = Arc::new(Mutex::new(Board::default()));
    let mut unknown_clip = Clipboard::new(&board);
    unknown_clip.dispatch_error = Some(DispatchError::OutcomeUnknown);
    let unknown = clipboard_delivery::paste(
        &mut unknown_clip,
        "hello",
        false,
        clipboard_delivery::PasteMode::Guarded(None),
        || Permission::Allowed,
        None,
    );
    assert_eq!(unknown.status(), InsertStatus::PasteSent);
    assert!(!matches!(
        unknown,
        clipboard_delivery::PasteResult::Sent | clipboard_delivery::PasteResult::Confirmed
    ));

    // 3. DispatchError::NotSent -> CopiedFallback.
    let board = Arc::new(Mutex::new(Board::default()));
    let mut not_sent_clip = Clipboard::new(&board);
    not_sent_clip.dispatch_error = Some(DispatchError::NotSent);
    let fallback = clipboard_delivery::paste(
        &mut not_sent_clip,
        "hello",
        false,
        clipboard_delivery::PasteMode::Guarded(None),
        || Permission::Allowed,
        None,
    );
    assert_eq!(fallback.status(), InsertStatus::CopiedFallback);
    assert!(!matches!(
        fallback,
        clipboard_delivery::PasteResult::Sent | clipboard_delivery::PasteResult::Confirmed
    ));

    // 4a. Target changed before clipboard write -> NotRequested.
    let board = Arc::new(Mutex::new(Board::default()));
    let mut stale_clip = Clipboard::new(&board);
    let stale = clipboard_delivery::paste(
        &mut stale_clip,
        "hello",
        false,
        clipboard_delivery::PasteMode::Guarded(None),
        || Permission::Moved,
        None,
    );
    assert_eq!(stale.status(), InsertStatus::NotRequested);
    assert!(!matches!(
        stale,
        clipboard_delivery::PasteResult::Sent | clipboard_delivery::PasteResult::Confirmed
    ));

    // 4b. Target changed after clipboard write -> CopiedFallback.
    let board = Arc::new(Mutex::new(Board::default()));
    let mut late_stale_clip = Clipboard::new(&board);
    let mut checks = 0;
    let late_stale = clipboard_delivery::paste(
        &mut late_stale_clip,
        "hello",
        false,
        clipboard_delivery::PasteMode::Guarded(None),
        || {
            checks += 1;
            if checks == 1 {
                Permission::Allowed
            } else {
                Permission::Moved
            }
        },
        None,
    );
    assert_eq!(late_stale.status(), InsertStatus::CopiedFallback);
    assert!(!matches!(
        late_stale,
        clipboard_delivery::PasteResult::Sent | clipboard_delivery::PasteResult::Confirmed
    ));
}

#[test]
fn failed_native_write_after_clear_restores_only_an_uncontested_backup() {
    use openless_core::text_delivery::lease::{ClipboardItem, ClipboardSnapshot as Snapshot};

    struct Interrupted {
        session: clipboard_delivery::ClipboardSession,
        revision: u64,
        contents: Snapshot,
        failed_clear: Option<u64>,
        intervening_copy: bool,
        writes: usize,
        fail_restore: bool,
    }
    impl ClipboardDelivery for Interrupted {
        fn session(&self) -> clipboard_delivery::ClipboardSession {
            self.session.clone()
        }
        fn requires_rollback_snapshot(&self) -> bool { true }
        fn text(&mut self) -> Result<Option<String>, String> { unreachable!() }
        fn backup_snapshot(&mut self) -> Result<(Snapshot, Option<u64>), String> {
            Ok((self.contents.clone(), self.sequence()))
        }
        fn sequence(&self) -> Option<u64> { Some(self.revision) }
        fn take_owned_failed_clear(&mut self) -> Option<u64> { self.failed_clear.take() }
        fn paste(&mut self, current: impl FnOnce(&mut Self) -> bool) -> Result<(), DispatchError> {
            if !current(self) {
                return Err(DispatchError::NotSent);
            }
            panic!("failed write must not dispatch")
        }
        fn wait_for_consumption(&mut self) {
            panic!("nothing was dispatched")
        }
        fn restore_items(
            &mut self,
            items: &[ClipboardItem],
            expected: u64,
        ) -> Result<bool, String> {
            assert_eq!(expected, self.revision);
            self.writes += 1;
            self.contents = Snapshot::Items(items.into());
            self.revision += 1;
            Ok(true)
        }
        fn write_text(
            &mut self,
            text: &str,
            expected: Option<u64>,
            _: openless_core::text_delivery::lease::WriteIntent,
        ) -> Result<bool, String> {
            if expected.is_some() && self.sequence() != expected {
                return Ok(false);
            }
            self.writes += 1;
            assert!(self.writes <= 2);
            self.revision += 1;
            if text == "original" && !self.fail_restore {
                self.contents = Snapshot::Text(text.into());
                return Ok(true);
            }
            self.contents = Snapshot::Empty;
            self.failed_clear = Some(self.revision);
            if self.intervening_copy {
                self.revision += 1;
                self.contents = Snapshot::Text("newer copy".into());
            }
            Err("native write rejected".into())
        }
    }
    let item = ClipboardItem(vec![("format".into(), vec![1])]);
    for restore in [false, true] {
        for (contents, race, fail_restore, writes) in [
            (Snapshot::Text("original".into()), false, false, 2),
            (Snapshot::Text("original".into()), true, false, 1),
            (Snapshot::Text("original".into()), false, true, 2),
            (Snapshot::Empty, false, false, 1),
            (Snapshot::Items(vec![item.clone(), item.clone()].into()), false, false, 2),
            (Snapshot::NonText, false, false, 0),
        ] {
            let mut board = Interrupted {
                session: Default::default(),
                revision: 10, contents: contents.clone(), failed_clear: None,
                intervening_copy: race, writes: 0, fail_restore,
            };
            assert_eq!(
                clipboard_delivery::paste(
                    &mut board,
                    "new",
                    restore,
                    clipboard_delivery::PasteMode::Guarded(Some(10)),
                    || Permission::Allowed,
                    None
                )
                .status(),
                InsertStatus::Failed,
            );
            assert_eq!(board.writes, writes);
            let expected = if race {
                Snapshot::Text("newer copy".into())
            } else if fail_restore {
                Snapshot::Empty
            } else {
                contents
            };
            assert_eq!(board.contents, expected);
        }
    }
}

#[test]
fn rollback_only_snapshot_is_discarded_after_success_and_explicit_copy_skips_backup() {
    use openless_core::text_delivery::lease::WriteIntent;
    let board = Arc::new(Mutex::new(RichBoard {
        state: RichState::Text("original".into()),
        ..Default::default()
    }));
    let mut clipboard = RichClipboard::new(&board, true);
    clipboard.destructive = true;
    assert_eq!(
        clipboard_delivery::paste(
            &mut clipboard,
            "speech",
            false,
            clipboard_delivery::PasteMode::Guarded(None),
            || Permission::Allowed,
            None
        )
        .status(),
        InsertStatus::PasteSent
    );
    {
        let guard = board.lock().unwrap();
        assert!(matches!(&guard.state, RichState::Text(text) if text == "speech"));
        assert_eq!(guard.intents, [WriteIntent::Explicit]);
    }
    clipboard_delivery::copy(
        &mut clipboard,
        "copy",
        clipboard_delivery::CopyMode::Explicit,
        || true,
    )
    .unwrap();
    assert_eq!(board.lock().unwrap().backup_calls, 1);
}

#[test]
fn dictation_only_offers_owned_text_and_never_reissues_an_uncertain_paste() {
    use clipboard_delivery::{PasteMode, PasteResult};
    for (dispatch, result, writes, expected, sent) in [
        (None, PasteResult::Sent, 3, "original", 1),
        (
            Some(DispatchError::OutcomeUnknown),
            PasteResult::Uncertain,
            3,
            "original",
            1,
        ),
        (
            Some(DispatchError::NotSent),
            PasteResult::Copied,
            2,
            "speech",
            0,
        ),
    ] {
        let board = Arc::new(Mutex::new(Board::default()));
        external_copy(&board, "original");
        let mut clipboard = Clipboard::new(&board);
        let captured = PasteMode::Dictation(clipboard.sequence());
        clipboard.dispatch_error = dispatch;
        let actual = clipboard_delivery::paste(
            &mut clipboard,
            "speech",
            true,
            captured,
            || Permission::Allowed,
            None,
        );
        assert_eq!(actual, result);
        let state = board.lock().unwrap();
        assert_eq!(state.text.as_deref(), Some(expected));
        assert_eq!(state.revision, writes);
        assert_eq!(state.dispatched.len(), sent);
        assert_eq!(state.consumed.len(), sent);
        if actual == PasteResult::Uncertain {
            assert_eq!(
                actual.outcome().unwrap(),
                openless_core::InsertOutcome::PasteSent
            );
        }
    }
}

#[test]
fn late_guards_restore_on_cancellation_and_never_clobber_a_newer_copy() {
    use clipboard_delivery::{PasteMode, PasteResult};
    for restore in [false, true] {
        for (guard, status, final_text) in [
            (Permission::Cancelled, PasteResult::Cancelled, "original"),
            (Permission::Secure, PasteResult::Secure, "original"),
            (Permission::Moved, PasteResult::Copied, "speech"),
        ] {
            for intervenes in [false, true] {
                let board = Arc::new(Mutex::new(Board::default()));
                external_copy(&board, "original");
                let mut clipboard = Clipboard::new(&board);
                let captured = PasteMode::Dictation(clipboard.sequence());
                let result = clipboard_delivery::paste(
                    &mut clipboard,
                    "speech",
                    restore,
                    captured,
                    || {
                        if board.lock().unwrap().revision == 1 {
                            return Permission::Allowed;
                        }
                        if intervenes {
                            external_copy(&board, "user copy");
                        }
                        guard
                    },
                    None,
                );
                if intervenes {
                    assert_ne!(result, PasteResult::Copied);
                    assert_eq!(
                        result,
                        if guard == Permission::Moved {
                            PasteResult::Protected
                        } else {
                            status
                        }
                    );
                } else {
                    assert_eq!(result, status);
                }
                let state = board.lock().unwrap();
                assert!(state.dispatched.is_empty() && state.consumed.is_empty());
                assert_eq!(
                    state.text.as_deref(),
                    Some(if intervenes { "user copy" } else { final_text })
                );
            }
        }
    }
}

#[test]
fn a_missing_field_allows_one_guarded_copy_but_protected_or_newer_data_wins() {
    use clipboard_delivery::{PasteMode, PasteResult};
    for restore in [false, true] {
        for permission in [Permission::Allowed, Permission::Moved] {
            let board = Arc::new(Mutex::new(RichBoard {
                state: RichState::NonText,
                ..Default::default()
            }));
            let mut clipboard = RichClipboard::new(&board, true);
            let captured = PasteMode::Dictation(clipboard.sequence());
            let result = clipboard_delivery::paste(
                &mut clipboard,
                "speech",
                restore,
                captured,
                || permission,
                None,
            );
            assert_eq!(result, PasteResult::Protected);
            let state = board.lock().unwrap();
            assert_eq!(state.state, RichState::NonText);
            assert!(state.dispatched.is_empty());
            assert_eq!(state.text_writes, 0);
        }
        let board = Arc::new(Mutex::new(Board::default()));
        external_copy(&board, "old");
        let mut clipboard = Clipboard::new(&board);
        let captured = PasteMode::Dictation(clipboard.sequence());
        assert_eq!(
            clipboard_delivery::paste(
                &mut clipboard,
                "speech",
                restore,
                captured,
                || Permission::Moved,
                None
            ),
            PasteResult::Copied
        );
        let state = board.lock().unwrap();
        assert_eq!(state.text.as_deref(), Some("speech"));
        assert!(state.dispatched.is_empty());
        assert_eq!(state.revision, 2);
    }
}

#[test]
fn empty_dictation_cannot_create_a_copied_card() {
    use clipboard_delivery::{PasteMode, PasteResult};
    let board = Arc::new(Mutex::new(Board::default()));
    let mut clipboard = Clipboard::new(&board);
    let captured = PasteMode::Dictation(clipboard.sequence());
    let result = clipboard_delivery::paste(
        &mut clipboard,
        "",
        true,
        captured,
        || panic!("empty"),
        None,
    );
    assert_eq!(result, PasteResult::Skipped);
    assert_eq!(board.lock().unwrap().revision, 0);
}

#[test]
fn recovery_copy_never_replaces_protected_or_changed_data() {
    use clipboard_delivery::CopyMode;
    for (before, protected) in [(RichState::Empty, false), (RichState::NonText, true)] {
        let board = Arc::new(Mutex::new(RichBoard {
            state: before,
            ..Default::default()
        }));
        let mut clipboard = RichClipboard::new(&board, true);
        let captured = CopyMode::Recovery(clipboard.sequence());
        let result = clipboard_delivery::copy(&mut clipboard, "speech", captured, || true);
        if protected {
            assert_eq!(result.unwrap_err(), "insert_clipboard_protected");
            assert_eq!(board.lock().unwrap().state, RichState::NonText);
        } else {
            assert_eq!(result.unwrap(), Some(2));
            assert_eq!(
                board.lock().unwrap().state,
                RichState::Text("speech".into())
            );
        }
        assert_eq!(board.lock().unwrap().text_writes, usize::from(!protected));
    }
    let board = Arc::new(Mutex::new(Board::default()));
    external_copy(&board, "original");
    let mut clipboard = Clipboard::new(&board);
    let captured = CopyMode::Recovery(clipboard.sequence());
    let result = clipboard_delivery::copy(&mut clipboard, "speech", captured, || {
        external_copy(&board, "new");
        true
    })
    .unwrap();
    assert_eq!(result, None);
    assert_eq!(board.lock().unwrap().text.as_deref(), Some("new"));
}

#[test]
fn event_creation_failure_during_cancellation_restores_without_a_copy_receipt() {
    use clipboard_delivery::{PasteMode, PasteResult};
    use std::sync::atomic::{AtomicBool, Ordering};
    for (permission, expected) in [
        (Permission::Cancelled, PasteResult::Cancelled),
        (Permission::Secure, PasteResult::Secure),
    ] {
        let board = Arc::new(Mutex::new(Board::default()));
        external_copy(&board, "original");
        let mut clipboard = Clipboard::new(&board);
        let captured = PasteMode::Dictation(clipboard.sequence());
        clipboard.dispatch_error = Some(DispatchError::NotSent);
        let unavailable = Arc::new(AtomicBool::new(false));
        let after = unavailable.clone();
        clipboard.during_preparation = Some(Box::new(move || after.store(true, Ordering::Release)));
        assert_eq!(
            clipboard_delivery::paste(
                &mut clipboard,
                "private",
                false,
                captured,
                || if unavailable.load(Ordering::Acquire) {
                    permission
                } else {
                    Permission::Allowed
                },
                None
            ),
            expected
        );
        let state = board.lock().unwrap();
        assert_eq!(state.text.as_deref(), Some("original"));
        assert_eq!(state.revision, 3);
        assert!(state.dispatched.is_empty() && state.consumed.is_empty());
    }
}

#[test]
fn a_newer_clipboard_wins_between_the_snapshot_and_the_only_publication() {
    use clipboard_delivery::{PasteMode, PasteResult};
    for permission in [Permission::Allowed, Permission::Moved] {
        let board = Arc::new(Mutex::new(Board::default()));
        external_copy(&board, "original");
        let mut clipboard = Clipboard::new(&board);
        let captured = PasteMode::Dictation(clipboard.sequence());
        let mut checks = 0;
        let result = clipboard_delivery::paste(
            &mut clipboard,
            "speech",
            true,
            captured,
            || {
                checks += 1;
                if checks == 2 {
                    external_copy(&board, "user copy");
                }
                permission
            },
            None,
        );
        assert_eq!(result, PasteResult::Protected);
        assert_eq!(
            result.outcome().unwrap_err().message,
            "insert_clipboard_protected"
        );
        let state = board.lock().unwrap();
        assert_eq!(state.text.as_deref(), Some("user copy"));
        assert_eq!(state.revision, 2);
        assert!(state.dispatched.is_empty() && state.consumed.is_empty());
    }
}

#[test]
fn recognition_cannot_authorize_replacing_a_later_copy_even_of_the_same_bytes() {
    use clipboard_delivery::{CopyMode, PasteMode, PasteResult};
    for captured in [Some(1), None] {
        for current in ["old", "new"] {
            let board = Arc::new(Mutex::new(Board::default()));
            external_copy(&board, "old");
            let mut clipboard = Clipboard::new(&board);
            external_copy(&board, current);
            assert_eq!(
                clipboard_delivery::copy(
                    &mut clipboard,
                    "speech",
                    CopyMode::Recovery(captured),
                    || true
                )
                .unwrap_err(),
                "insert_clipboard_protected"
            );
            assert_eq!(
                clipboard_delivery::paste(
                    &mut clipboard,
                    "speech",
                    false,
                    PasteMode::Dictation(captured),
                    || Permission::Moved,
                    None
                ),
                PasteResult::Protected
            );
            let state = board.lock().unwrap();
            assert_eq!(state.revision, 2);
            assert_eq!(state.text.as_deref(), Some(current));
            assert!(state.dispatched.is_empty() && state.consumed.is_empty());
        }
    }
}

#[test]
fn a_later_copy_is_only_borrowed_and_cannot_become_a_manual_paste() {
    use clipboard_delivery::{PasteMode, PasteResult};
    for restore in [false, true] {
        for (dispatch, result, sent) in [
            (None, PasteResult::Sent, 1),
            (Some(DispatchError::NotSent), PasteResult::Protected, 0),
            (
                Some(DispatchError::OutcomeUnknown),
                PasteResult::Uncertain,
                1,
            ),
        ] {
            let board = Arc::new(Mutex::new(Board::default()));
            external_copy(&board, "old");
            let mut clipboard = Clipboard::new(&board);
            let mode = PasteMode::Dictation(clipboard.sequence());
            external_copy(&board, "copied during recognition");
            clipboard.dispatch_error = dispatch;
            assert_eq!(
                clipboard_delivery::paste(
                    &mut clipboard,
                    "speech",
                    restore,
                    mode,
                    || Permission::Allowed,
                    None
                ),
                result
            );
            let state = board.lock().unwrap();
            assert_eq!(state.text.as_deref(), Some("copied during recognition"));
            assert_eq!(state.revision, 4);
            assert_eq!(state.dispatched.len(), sent);
            assert_eq!(state.consumed.len(), sent);
        }
    }
}

#[test]
fn late_target_loss_respects_the_loan_and_any_copy_after_publication() {
    use clipboard_delivery::{PasteMode, PasteResult};
    for user_copies_again in [false, true] {
        let board = Arc::new(Mutex::new(Board::default()));
        let mut clipboard = Clipboard::new(&board);
        let mode = PasteMode::Dictation(clipboard.sequence());
        external_copy(&board, "during recognition");
        let changed = Arc::clone(&board);
        clipboard.during_preparation = Some(Box::new(move || {
            if user_copies_again {
                external_copy(&changed, "during dispatch");
            }
        }));
        assert_eq!(
            clipboard_delivery::paste(
                &mut clipboard,
                "speech",
                false,
                mode,
                || if board.lock().unwrap().revision > 1 {
                    Permission::Moved
                } else {
                    Permission::Allowed
                },
                None
            ),
            PasteResult::Protected
        );
        let state = board.lock().unwrap();
        assert!(state.dispatched.is_empty());
        assert_eq!(state.revision, 3);
        assert_eq!(
            state.text.as_deref(),
            Some(if user_copies_again {
                "during dispatch"
            } else {
                "during recognition"
            })
        );
    }
}

#[test]
fn deferred_consumption_restores_a_later_user_copy_even_without_confirmation() {
    use clipboard_delivery::{PasteMode, PasteResult};
    use openless_core::text_delivery::lease::{LeaseCoordinator, WriteIntent};
    for verify in [false, true] {
        let board = Arc::new(Mutex::new(RichBoard {
            state: RichState::Text("mine".into()),
            revision: Some(6),
            ..Default::default()
        }));
        let leases = LeaseCoordinator::new(Arc::new(RichLeaseBackend(Arc::clone(&board))));
        let mut clipboard = RichClipboard::with_coordinator(&board, &leases, Duration::ZERO);
        let mut unconfirmed = || false;
        let result = clipboard_delivery::paste(
            &mut clipboard,
            "speech",
            false,
            PasteMode::Dictation(Some(5)),
            || Permission::Allowed,
            if verify { Some(&mut unconfirmed) } else { None },
        );
        assert_eq!(
            result,
            if verify {
                PasteResult::Unconfirmed { retained: false }
            } else {
                PasteResult::Sent
            }
        );
        leases.flush_on_exit();
        let state = board.lock().unwrap();
        assert_eq!(state.dispatched, ["speech"]);
        assert_eq!(
            state.intents,
            [WriteIntent::Transient, WriteIntent::Restore]
        );
        assert_eq!(state.state, RichState::Text("mine".into()));
        assert_eq!(state.revision, Some(8));
    }
}

#[test]
fn a_private_clipboard_never_waits_for_an_unrelated_session() {
    let first = Arc::new(Mutex::new(Board::default()));
    let shared = Clipboard::new(&first).session();
    let other = Arc::new(Mutex::new(Board::default()));
    let independent = Clipboard::new(&other).session();
    let _held = shared.lock();
    assert!(Clipboard::new(&first).session().try_lock().is_none());
    assert!(independent.try_lock().is_some());
    let mut second = Clipboard::new(&other);
    assert_eq!(
        clipboard_delivery::copy(
            &mut second,
            "private",
            clipboard_delivery::CopyMode::Explicit,
            || true,
        )
        .unwrap(),
        Some(1),
    );
    assert_eq!(other.lock().unwrap().text.as_deref(), Some("private"));
    assert_eq!(first.lock().unwrap().text, None);
}
