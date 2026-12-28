//! Controlled regression of the production clipboard-to-paste boundary, without OS I/O.

use openless_desktop_host::insertion::clipboard_delivery;

use clipboard_delivery::{ClipboardDelivery, DispatchError};
use openless_core::shared_types::InsertStatus;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
struct Board {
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
    fn text(&mut self) -> Result<Option<String>, String> {
        if self.backup_error {
            Err("clipboard occupied".into())
        } else {
            Ok(self.board.lock().unwrap().text.clone())
        }
    }

    fn set_text(&mut self, text: &str) -> Result<(), String> {
        external_copy(&self.board, text);
        Ok(())
    }

    fn sequence(&self) -> Option<u64> {
        Some(self.board.lock().unwrap().revision)
    }

    fn prepare_paste(&mut self) {
        if let Some(action) = self.during_preparation.take() {
            action();
        }
    }

    fn paste(&mut self) -> Result<(), DispatchError> {
        if matches!(self.dispatch_error, Some(DispatchError::NotSent)) {
            return Err(self.dispatch_error.take().unwrap());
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
    let delivery = clipboard_delivery::insert_with_certainty(
        &mut clipboard, "dictation", true, None, || current.load(Ordering::Acquire),
    );
    assert!(!delivery.dispatch_confirmed);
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
    let delivery =
        clipboard_delivery::insert_with_certainty(&mut clipboard, "dictation", true, None, || {
            checks += 1;
            checks == 1
        });
    assert_eq!(delivery.status, InsertStatus::NotRequested);
    assert!(!delivery.dispatch_confirmed);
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
        let result = clipboard_delivery::insert_with_certainty(
            &mut clipboard,
            "private",
            true,
            None,
            || {
                if board.lock().unwrap().revision == 1 {
                    return true;
                }
                if let Some(text) = replacement {
                    external_copy(&board, text);
                }
                false
            },
        );
        assert_eq!(result.status, InsertStatus::NotRequested);
        assert!(!result.dispatch_confirmed);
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
    use openless_desktop_host::insertion::lease::{ClipboardItem, ClipboardSnapshot};

    struct RichPaste {
        revision: u64,
        original: Vec<ClipboardItem>,
        fail_restore: bool,
        attempts: usize,
    }

    impl ClipboardDelivery for RichPaste {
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
        fn set_text(&mut self, text: &str) -> Result<(), String> {
            assert_eq!(text, "private");
            self.revision += 1;
            Ok(())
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
        fn paste(&mut self) -> Result<(), DispatchError> {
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
                revision: 1,
                fail_restore,
                original: vec![
                    ClipboardItem(vec![("html".into(), vec![1, 2])]),
                    ClipboardItem(vec![("image".into(), vec![3, 4])]),
                ],
                attempts: 0,
            };
            let mut checks = 0;
            let result = clipboard_delivery::insert_with_certainty(
                &mut clipboard,
                "private",
                restore,
                None,
                || {
                    checks += 1;
                    !cancelled || checks < 3
                },
            );
            assert!(!result.dispatch_confirmed);
            assert_eq!(clipboard.attempts, usize::from(!cancelled));
            let restored = restore && !fail_restore;
            assert_eq!(clipboard.revision, if restored { 3 } else { 2 });
            assert_eq!(
                result.status,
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
            clipboard_delivery::insert_with(&mut a, "result A", restore, None, || {
                if pending.lock().unwrap().revision == 2 {
                    prepared_tx.send(()).unwrap();
                    dispatch_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                }
                true
            })
        });
        prepared_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let mut b = Clipboard::new(&board);
        let (started_tx, started_rx) = mpsc::channel();
        let (copied_tx, copied_rx) = mpsc::channel();
        let protection = std::thread::spawn(move || {
            started_tx.send(()).unwrap();
            // Both protect_original and explicit Copy use this production entry.
            clipboard_delivery::copy_with(&mut b, "  original B\n", || true).unwrap();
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
    let revision = clipboard_delivery::copy_with(&mut clipboard, &original, || true).unwrap();
    assert_eq!(
        clipboard_delivery::insert_with(&mut clipboard, "result A", true, revision, || true),
        InsertStatus::PasteSent,
    );
    assert_eq!(
        board.lock().unwrap().text.as_deref(),
        Some(original.as_str())
    );
    assert_eq!(
        clipboard_delivery::insert_with(&mut clipboard, "result B", true, None, || true),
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
    let status = clipboard_delivery::insert_with(&mut clipboard, "result A", true, None, || {
        if board.lock().unwrap().revision == 2 {
            external_copy(&board, "result A");
        }
        true
    });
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
        let revision = clipboard_delivery::copy_with(&mut clipboard, "original", || true).unwrap();
        let external = Arc::clone(&board);
        clipboard.during_consumption = Some(Box::new(move || {
            let mut board = external.lock().unwrap();
            // None models a newly copied image with no text format.
            board.text = new_copy.map(str::to_string);
            board.revision += 1;
        }));
        assert_eq!(
            clipboard_delivery::insert_with(&mut clipboard, "result A", true, revision, || true),
            InsertStatus::PasteSent,
        );
        assert!(!clipboard_delivery::copy_if_current_with(
            &mut clipboard,
            "late fallback",
            revision,
            || true,
        )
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
    let revision = clipboard_delivery::copy_with(&mut clipboard, "original", || true).unwrap();
    external_copy(&board, "original");
    assert_eq!(
        clipboard_delivery::insert_with(&mut clipboard, "result", true, revision, || true),
        InsertStatus::NotRequested,
    );
    assert!(
        !clipboard_delivery::copy_if_current_with(&mut clipboard, "result", revision, || true,)
            .unwrap()
    );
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
        let revision = clipboard_delivery::copy_with(&mut clipboard, "original", || true).unwrap();
        clipboard.dispatch_error = Some(if uncertain {
            DispatchError::OutcomeUnknown
        } else {
            DispatchError::NotSent
        });
        let status =
            clipboard_delivery::insert_with(&mut clipboard, "result", true, revision, || true);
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
        let gate = clipboard_delivery::lock();
        assert!(clipboard_delivery::try_lock().is_none());
        let captured = (7u64, (5u64, 8u64), " original ".to_string());
        let current = Arc::new(Mutex::new((captured.clone(), false)));
        let check = Arc::clone(&current);
        let mut clipboard = Clipboard::new(&board);
        let (started_tx, started_rx) = mpsc::channel();
        let waiting = std::thread::spawn(move || {
            started_tx.send(()).unwrap();
            // Controlled target adapter: the native caller supplies the same four checks.
            clipboard_delivery::insert_with(&mut clipboard, "result", true, Some(1), || {
                let current = check.lock().unwrap();
                !current.1 && current.0 == captured
            })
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
            assert!(
                clipboard_delivery::copy_with(&mut next, "cancelled original", || false).is_err()
            );
            assert!(!clipboard_delivery::copy_if_current_with(
                &mut next,
                "cancelled fallback",
                Some(1),
                || false,
            )
            .unwrap());
        }
        assert_eq!(
            clipboard_delivery::insert_with(&mut next, "next result", true, Some(1), || true),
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
        clipboard_delivery::insert_with(&mut clipboard, "result", true, Some(1), || true),
        InsertStatus::Failed,
    );
    assert_eq!(board.lock().unwrap().revision, 1);
    assert!(board.lock().unwrap().dispatched.is_empty());
    clipboard.backup_error = false;
    clipboard.backup_error = false;
    clipboard_delivery::copy_with(&mut clipboard, "next explicit copy", || true).unwrap();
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
        let result = clipboard_delivery::insert_with_confirmation(
            &mut clipboard,
            "完整 result\n尾",
            true,
            None,
            || true,
            Some(|| confirmed),
        );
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
        clipboard_delivery::copy_with(&mut clipboard, "manual fallback", || true).unwrap();
        assert_eq!(
            board.lock().unwrap().text.as_deref(),
            Some("manual fallback")
        );
        clipboard_delivery::copy_with(&mut clipboard, "user new copy", || true).unwrap();
        assert_eq!(board.lock().unwrap().text.as_deref(), Some("user new copy"));
    }
}

#[test]
fn a_successful_set_without_retained_text_is_not_a_copy_receipt() {
    struct Lost;
    impl ClipboardDelivery for Lost {
        fn text(&mut self) -> Result<Option<String>, String> {
            Ok(Some("old".into()))
        }
        fn set_text(&mut self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn sequence(&self) -> Option<u64> {
            Some(1)
        }
        fn paste(&mut self) -> Result<(), DispatchError> {
            panic!("copy never pastes")
        }
        fn wait_for_consumption(&mut self) {
            panic!("copy never dispatches")
        }
    }
    assert!(clipboard_delivery::copy_with(&mut Lost, "complete result", || true).is_err());
}

#[test]
fn stable_ordinary_paste_restores_on_dispatch_without_requiring_a_receipt() {
    for restore in [false, true] {
        let board = Arc::new(Mutex::new(Board::default()));
        external_copy(&board, "old clipboard");
        let mut clipboard = Clipboard::new(&board);
        assert_eq!(
            clipboard_delivery::insert_with(
                &mut clipboard,
                "完整 result\n尾",
                restore,
                None,
                || true,
            ),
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
    state: RichState,
    revision: Option<u64>,
    backup_calls: usize,
    text_reads: usize,
    text_writes: usize,
    clears: usize,
    intents: Vec<openless_desktop_host::insertion::lease::WriteIntent>,
    dispatched: Vec<String>,
    backup_error: bool,
    on_backup: Option<BackupHook>,
    crlf_normalize_on_write: bool,
}

impl Default for RichBoard {
    fn default() -> Self {
        Self {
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
    coordinator:
        Option<Arc<openless_desktop_host::insertion::lease::LeaseCoordinator<RichLeaseBackend>>>,
    lease_window: Duration,
    synchronous_waits: usize,
}

struct RichLeaseBackend(Arc<Mutex<RichBoard>>);

impl openless_desktop_host::insertion::lease::LeaseBackend for RichLeaseBackend {
    fn current_revision(&self) -> Option<u64> {
        self.0.lock().unwrap().revision
    }

    fn restore_if_revision(
        &self,
        snapshot: &openless_desktop_host::insertion::lease::ClipboardSnapshot,
        expected: u64,
    ) -> Result<bool, String> {
        use openless_desktop_host::insertion::lease::{ClipboardSnapshot, WriteIntent};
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
        coordinator: &Arc<
            openless_desktop_host::insertion::lease::LeaseCoordinator<RichLeaseBackend>,
        >,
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
            openless_desktop_host::insertion::lease::ClipboardSnapshot,
            Option<u64>,
        ),
        String,
    > {
        use openless_desktop_host::insertion::lease::ClipboardSnapshot;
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

    fn set_text(&mut self, text: &str) -> Result<(), String> {
        self.write_text_with_intent(
            text,
            None,
            openless_desktop_host::insertion::lease::WriteIntent::Explicit,
        )?;
        Ok(())
    }

    fn write_text_with_intent(
        &mut self,
        text: &str,
        expected: Option<u64>,
        intent: openless_desktop_host::insertion::lease::WriteIntent,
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

    fn clear_if_revision(&mut self, expected: Option<u64>) -> Result<bool, String> {
        let Some(exp) = expected else {
            return Ok(false);
        };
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

    fn paste(&mut self) -> Result<(), DispatchError> {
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

    fn wait_for_active_lease(&mut self) {
        if let Some(coord) = &self.coordinator {
            coord.wait_for_active_lease();
        }
    }

    fn has_active_consuming_lease(&mut self) -> bool {
        self.coordinator
            .as_ref()
            .is_some_and(|coord| coord.has_active_consuming_lease())
    }

    fn inspect_inherited_backup(
        &mut self,
    ) -> Option<(
        openless_desktop_host::insertion::lease::ClipboardSnapshot,
        u64,
    )> {
        self.coordinator
            .as_ref()
            .and_then(|coord| coord.inspect_inherited_backup())
    }

    fn clear_expired_lease(&mut self) {
        if let Some(coord) = &self.coordinator {
            coord.clear_lease();
        }
    }

    fn settle_expired_lease_unless(&mut self, skip_if_revision: Option<u64>) {
        if let Some(coord) = &self.coordinator {
            coord.settle_expired_restore_unless(skip_if_revision);
        }
    }

    fn supports_deferred_lease(&self) -> bool {
        self.coordinator.is_some()
    }

    fn handoff_deferred_lease(
        &mut self,
        mut lease: openless_desktop_host::insertion::lease::DeferredPasteLease,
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
    use openless_desktop_host::insertion::lease::WriteIntent;
    let board = Arc::new(Mutex::new(RichBoard {
        state: RichState::NonText,
        backup_error: true,
        ..Default::default()
    }));
    let mut clipboard = RichClipboard::new(&board, true);
    assert_eq!(
        clipboard_delivery::insert_with(&mut clipboard, "direct paste", false, None, || true),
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

    let rev = clipboard_delivery::copy_with(&mut clipboard, "explicit copy", || true).unwrap();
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
        clipboard_delivery::insert_with(&mut clipboard, "temp paste", true, None, || true),
        InsertStatus::Failed
    );
    {
        let guard = board.lock().unwrap();
        assert_eq!(guard.state, RichState::NonText);
        assert_eq!(guard.revision, Some(1));
        assert_eq!(guard.text_writes, 0);
        assert!(guard.dispatched.is_empty());
    }
    assert!(clipboard_delivery::copy_with(&mut clipboard, "manual copy", || true).is_ok());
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
        clipboard_delivery::insert_with(&mut clipboard, "pasted", true, None, || true),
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
        clipboard_delivery::insert_with(&mut no_rev, "paste", true, None, || true),
        InsertStatus::Failed
    );
    assert!(
        !clipboard_delivery::copy_if_current_with(&mut no_rev, "fallback", None, || true).unwrap()
    );
    assert!(!no_rev.set_text_if_revision("blind", None).unwrap());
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
        clipboard_delivery::insert_with(&mut race, "paste", true, None, || true),
        InsertStatus::NotRequested
    );
    let guard = race_board.lock().unwrap();
    assert_eq!(guard.state, RichState::Text("fresh user copy".into()));
    assert_eq!(guard.revision, Some(6));
    assert!(guard.dispatched.is_empty());
}

#[test]
fn windows_crlf_normalization_on_readback_does_not_fail_retention_or_ownership() {
    use openless_desktop_host::insertion::lease::same_clipboard_text;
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
    assert!(clipboard_delivery::copy_with(&mut clipboard, "line1\nline2", || true).is_ok());
    assert_eq!(
        clipboard_delivery::insert_with(&mut clipboard, "paste1\npaste2", true, None, || true),
        InsertStatus::PasteSent
    );
    assert_eq!(
        board.lock().unwrap().state,
        RichState::Text("line1\r\nline2".into())
    );
}

#[test]
fn short_dictation_returns_before_the_paste_window_and_capture_preserves_the_original() {
    use openless_desktop_host::insertion::lease::{LeaseCoordinator, DEFAULT_CONSUMPTION_WINDOW};

    for text in ["cargo test", "检查当前分支", "fix 这段 Rust 代码"] {
        let board = Arc::new(Mutex::new(RichBoard {
            state: RichState::Text("previous".into()),
            ..Default::default()
        }));
        let coordinator = LeaseCoordinator::new(Arc::new(RichLeaseBackend(Arc::clone(&board))));
        let mut clipboard =
            RichClipboard::with_coordinator(&board, &coordinator, DEFAULT_CONSUMPTION_WINDOW);
        let result =
            clipboard_delivery::insert_with_certainty(&mut clipboard, text, true, None, || true);
        assert_eq!(result.status, InsertStatus::PasteSent);
        assert!(result.dispatch_confirmed);
        assert_eq!(clipboard.synchronous_waits, 0);
        assert!(coordinator.has_active_consuming_lease());
        assert_eq!(board.lock().unwrap().dispatched, [text]);
        {
            // A subsequent selection still needs the original clipboard, even
            // if the background restore has not acquired the lock yet.
            let _capture = clipboard_delivery::acquire_capture_lock(&mut clipboard);
            assert_eq!(
                board.lock().unwrap().state,
                RichState::Text("previous".into())
            );
        }
        coordinator.flush_on_exit();
    }
}

#[test]
fn deferred_lease_releases_global_lock_protects_consumption_chains_and_flushes_on_exit() {
    use openless_desktop_host::insertion::lease::LeaseCoordinator;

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
        clipboard_delivery::insert_with(&mut a, "result A", true, None, || true),
        InsertStatus::PasteSent
    );
    {
        let _non_clipboard_op = clipboard_delivery::lock();
        assert!(
            coordinator.has_active_consuming_lease(),
            "global delivery lock must be acquirable while the consumption window is still active"
        );
    }

    // Competing explicit copy waits for Paste A's consumption window, then cancels restore.
    let mut b = RichClipboard::with_coordinator(&board, &coordinator, window);
    clipboard_delivery::copy_with(&mut b, "explicit B", || true).unwrap();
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
        clipboard_delivery::insert_with(&mut c1, "result 1", true, None, || true),
        InsertStatus::PasteSent
    );
    let mut c2 = RichClipboard::with_coordinator(&board, &coordinator, Duration::from_millis(40));
    assert_eq!(
        clipboard_delivery::insert_with(&mut c2, "result 2", true, None, || true),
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
    use openless_desktop_host::insertion::lease::LeaseCoordinator;

    let board = Arc::new(Mutex::new(RichBoard::default()));
    let leases = LeaseCoordinator::with_poll_slice(
        Arc::new(RichLeaseBackend(Arc::clone(&board))),
        Duration::from_millis(5),
    );
    let mut first = RichClipboard::with_coordinator(&board, &leases, Duration::ZERO);
    let mut second = RichClipboard::with_coordinator(&board, &leases, Duration::from_millis(70));
    let result = clipboard_delivery::insert_with_confirmation(
        &mut first,
        "confirmed",
        false,
        None,
        || true,
        Some(|| {
            assert_eq!(
                clipboard_delivery::insert_with(&mut second, "temporary", true, None, || true),
                InsertStatus::PasteSent
            );
            true
        }),
    );
    assert_eq!(result, InsertStatus::Inserted);
    leases.flush_on_exit();
    assert_eq!(
        board.lock().unwrap().state,
        RichState::Text("confirmed".into())
    );
}

#[test]
fn deferred_lease_external_copy_aborts_wait_early_and_exit_flush_restores_empty_board() {
    use openless_desktop_host::insertion::lease::LeaseCoordinator;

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
        clipboard_delivery::insert_with(&mut a, "pasted", true, None, || true),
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
        clipboard_delivery::insert_with(&mut c, "temporary", true, None, || true),
        InsertStatus::PasteSent
    );
    empty_coord.flush_on_exit();
    let guard = empty_board.lock().unwrap();
    assert_eq!(guard.state, RichState::Empty);
    assert_eq!(guard.clears, 1);
}

#[test]
fn insert_with_certainty_distinguishes_confirmed_paste_from_uncertain_or_fallback() {
    // 1. Confirmed Ok(()) paste -> PasteSent + dispatch_confirmed = true.
    let board = Arc::new(Mutex::new(Board::default()));
    let mut ok_clip = Clipboard::new(&board);
    let ok = clipboard_delivery::insert_with_certainty(&mut ok_clip, "hello", false, None, || true);
    assert_eq!(ok.status, InsertStatus::PasteSent);
    assert!(ok.dispatch_confirmed);

    // 2. DispatchError::OutcomeUnknown -> PasteSent + dispatch_confirmed = false.
    let board = Arc::new(Mutex::new(Board::default()));
    let mut unknown_clip = Clipboard::new(&board);
    unknown_clip.dispatch_error = Some(DispatchError::OutcomeUnknown);
    let unknown =
        clipboard_delivery::insert_with_certainty(&mut unknown_clip, "hello", false, None, || true);
    assert_eq!(unknown.status, InsertStatus::PasteSent);
    assert!(!unknown.dispatch_confirmed);

    // 3. DispatchError::NotSent -> CopiedFallback + dispatch_confirmed = false.
    let board = Arc::new(Mutex::new(Board::default()));
    let mut not_sent_clip = Clipboard::new(&board);
    not_sent_clip.dispatch_error = Some(DispatchError::NotSent);
    let fallback = clipboard_delivery::insert_with_certainty(
        &mut not_sent_clip,
        "hello",
        false,
        None,
        || true,
    );
    assert_eq!(fallback.status, InsertStatus::CopiedFallback);
    assert!(!fallback.dispatch_confirmed);

    // 4a. Target changed before clipboard write -> NotRequested + dispatch_confirmed = false.
    let board = Arc::new(Mutex::new(Board::default()));
    let mut stale_clip = Clipboard::new(&board);
    let stale = clipboard_delivery::insert_with_certainty(
        &mut stale_clip,
        "hello",
        false,
        None,
        || false,
    );
    assert_eq!(stale.status, InsertStatus::NotRequested);
    assert!(!stale.dispatch_confirmed);

    // 4b. Target changed after clipboard write -> CopiedFallback + dispatch_confirmed = false.
    let board = Arc::new(Mutex::new(Board::default()));
    let mut late_stale_clip = Clipboard::new(&board);
    let mut checks = 0;
    let late_stale = clipboard_delivery::insert_with_certainty(
        &mut late_stale_clip,
        "hello",
        false,
        None,
        || {
            checks += 1;
            checks == 1
        },
    );
    assert_eq!(late_stale.status, InsertStatus::CopiedFallback);
    assert!(!late_stale.dispatch_confirmed);
}

#[test]
fn failed_native_write_after_clear_restores_only_an_uncontested_backup() {
    use openless_desktop_host::insertion::lease::{ClipboardItem, ClipboardSnapshot as Snapshot};

    struct Interrupted {
        revision: u64,
        contents: Snapshot,
        failed_clear: Option<u64>,
        intervening_copy: bool,
        writes: usize,
        fail_restore: bool,
    }
    impl ClipboardDelivery for Interrupted {
        fn requires_rollback_snapshot(&self) -> bool { true }
        fn text(&mut self) -> Result<Option<String>, String> { unreachable!() }
        fn backup_snapshot(&mut self) -> Result<(Snapshot, Option<u64>), String> {
            Ok((self.contents.clone(), self.sequence()))
        }
        fn sequence(&self) -> Option<u64> { Some(self.revision) }
        fn take_owned_failed_clear(&mut self) -> Option<u64> { self.failed_clear.take() }
        fn paste(&mut self) -> Result<(), DispatchError> { panic!("failed write must not dispatch") }
        fn wait_for_consumption(&mut self) { panic!("nothing was dispatched") }
        fn restore_items(&mut self, items: &[ClipboardItem], expected: u64) -> Result<bool, String> {
            assert_eq!(expected, self.revision);
            self.writes += 1;
            self.contents = Snapshot::Items(items.into());
            self.revision += 1;
            Ok(true)
        }
        fn set_text(&mut self, text: &str) -> Result<(), String> {
            self.writes += 1;
            assert!(self.writes <= 2);
            self.revision += 1;
            if text == "original" && !self.fail_restore {
                self.contents = Snapshot::Text(text.into());
                return Ok(());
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
                revision: 10, contents: contents.clone(), failed_clear: None,
                intervening_copy: race, writes: 0, fail_restore,
            };
            assert_eq!(
                clipboard_delivery::insert_with(&mut board, "new", restore, Some(10), || true),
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
    use openless_desktop_host::insertion::lease::WriteIntent;
    let board = Arc::new(Mutex::new(RichBoard {
        state: RichState::Text("original".into()),
        ..Default::default()
    }));
    let mut clipboard = RichClipboard::new(&board, true);
    clipboard.destructive = true;
    assert_eq!(
        clipboard_delivery::insert_with(&mut clipboard, "speech", false, None, || true),
        InsertStatus::PasteSent
    );
    {
        let guard = board.lock().unwrap();
        assert!(matches!(&guard.state, RichState::Text(text) if text == "speech"));
        assert_eq!(guard.intents, [WriteIntent::Explicit]);
    }
    clipboard_delivery::copy_with(&mut clipboard, "copy", || true).unwrap();
    assert_eq!(board.lock().unwrap().backup_calls, 1);
}
