use clipboard_delivery::{ClipboardDelivery, DispatchError, PasteResult};
use material_delivery::{
    Boundary, ClipboardPlan, EditPhase, MaterialBinding, MaterialClipboard, MaterialTarget,
    TargetContinuity,
};
use openless_core::dictation_references::DeliveryPart;
use openless_core::shared_types::InsertStatus;
use openless_core::text_delivery::clipboard_delivery;
use openless_core::text_delivery::lease::{DeferredPasteLease, WriteIntent};
use openless_core::text_delivery::material_delivery;
use openless_core::text_delivery::Permission;
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
};
struct Board {
    session: clipboard_delivery::ClipboardSession,
    value: String,
    revision: u64,
    sent: Vec<String>,
    reject_image: bool,
    interrupt_image: Option<bool>,
    failed_clear: Option<u64>,
    unknown: Option<usize>,
    external: bool,
    target: Arc<AtomicBool>,
    change_target: bool,
    receipt: Option<(u64, String)>,
    foreign_after_write: bool,
    foreign_on_copy: bool,
    paste_attempts: usize,
    image_not_sent: bool,
    reject_text: bool,
    move_at_dispatch: Option<(u64, u64)>,
    waits: usize,
    during_paste: Option<(Arc<tokio::sync::Notify>, std::sync::mpsc::Receiver<()>)>,
    intents: Vec<WriteIntent>,
    defer: bool,
    lease: Option<DeferredPasteLease>,
    cursor: Arc<Mutex<(u64, u64)>>,
    reselect_after: Option<usize>,
    activity: Arc<AtomicU64>,
    navigate_after: Option<usize>,
    text_writes: usize,
    image_writes: usize,
}
impl Default for Board {
    fn default() -> Self {
        Self {
            session: Default::default(),
            value: "original".into(),
            revision: 1,
            sent: vec![],
            reject_image: false,
            interrupt_image: None,
            failed_clear: None,
            unknown: None,
            external: false,
            target: Arc::new(AtomicBool::new(true)),
            change_target: false,
            receipt: None,
            foreign_after_write: false,
            foreign_on_copy: false,
            paste_attempts: 0,
            image_not_sent: false,
            reject_text: false,
            move_at_dispatch: None,
            waits: 0,
            during_paste: None,
            intents: vec![],
            defer: false,
            lease: None,
            cursor: Arc::new(Mutex::new((0, 0))),
            reselect_after: None,
            activity: Arc::new(AtomicU64::new(0)),
            navigate_after: None,
            text_writes: 0,
            image_writes: 0,
        }
    }
}
impl ClipboardDelivery for Board {
    fn session(&self) -> clipboard_delivery::ClipboardSession {
        self.session.clone()
    }
    fn requires_rollback_snapshot(&self) -> bool {
        self.interrupt_image.is_some()
    }
    fn take_owned_failed_clear(&mut self) -> Option<u64> {
        self.failed_clear.take()
    }
    fn text(&mut self) -> Result<Option<String>, String> {
        Ok(Some(self.value.clone()))
    }
    fn handoff_deferred_lease(&mut self, lease: DeferredPasteLease) -> bool {
        if !self.defer {
            return false;
        }
        self.lease = Some(lease);
        true
    }
    fn write_text(
        &mut self,
        text: &str,
        expected: Option<u64>,
        intent: WriteIntent,
    ) -> Result<bool, String> {
        if intent == WriteIntent::Restore {
            assert_eq!(self.waits, self.sent.len());
        }
        self.intents.push(intent);
        if expected.is_some() && self.sequence() != expected {
            return Ok(false);
        }
        self.text_writes += 1;
        self.value = text.into();
        self.revision += 1;
        self.receipt = Some((self.revision, self.value.clone()));
        if self.foreign_after_write || (self.foreign_on_copy && intent == WriteIntent::Explicit) {
            self.value = "external B".into();
            self.revision += 1;
        }
        Ok(true)
    }
    fn sequence(&self) -> Option<u64> {
        Some(self.revision)
    }
    fn owned_sequence(&self) -> Option<u64> {
        self.receipt.as_ref().map(|r| r.0)
    }
    fn owns_write(&mut self, receipt: Option<u64>) -> bool {
        self.receipt.as_ref().is_some_and(|(r, value)| {
            Some(*r) == receipt && *r == self.revision && value == &self.value
        })
    }
    fn paste(&mut self, current: impl FnOnce(&mut Self) -> bool) -> Result<(), DispatchError> {
        self.paste_attempts += 1;
        if let Some(position) = self.move_at_dispatch.take() {
            assert!(self.sent.is_empty());
            *self.cursor.lock().unwrap() = position;
        }
        if !current(self) {
            return Err(DispatchError::NotSent);
        }
        if self.reject_text && !self.value.starts_with("image:") {
            return Err(DispatchError::NotSent);
        }
        if self.image_not_sent && self.value.starts_with("image:") {
            return Err(DispatchError::NotSent);
        }
        self.sent.push(self.value.clone());
        if self.unknown == Some(self.sent.len()) {
            Err(DispatchError::OutcomeUnknown)
        } else {
            Ok(())
        }
    }
    fn wait_for_consumption(&mut self) {
        self.waits += 1;
        if let Some((started, cancellation)) = self.during_paste.take() {
            started.notify_one();
            cancellation
                .recv_timeout(std::time::Duration::from_secs(3))
                .expect("cancel must signal the native session before joining it");
            self.target.store(false, Ordering::Release);
        }
        let mut cursor = self.cursor.lock().unwrap();
        let delta = self
            .sent
            .last()
            .map(|text| {
                if text.starts_with("image:") {
                    1
                } else {
                    text.encode_utf16().count() as u64
                }
            })
            .unwrap_or(0);
        *cursor = (cursor.0 + delta, 0);
        if self.reselect_after == Some(self.sent.len()) {
            *cursor = (999, 5);
        }
        if self.navigate_after == Some(self.sent.len()) {
            self.activity.fetch_add(1, Ordering::AcqRel);
        }
        if self.external {
            self.value = "new user copy".into();
            self.revision += 1;
        }
        if self.change_target {
            self.target.store(false, Ordering::Release);
        }
    }
}
impl MaterialClipboard for Board {
    fn write_image(&mut self, path: &Path, expected: Option<u64>) -> Result<bool, String> {
        if expected.is_some() && self.sequence() != expected {
            return Ok(false);
        }
        self.image_writes += 1;
        if let Some(race) = self.interrupt_image {
            self.value.clear();
            self.revision += 1;
            self.failed_clear = Some(self.revision);
            if race {
                self.value = "external".into();
                self.revision += 1;
            }
            return Err("image write interrupted".into());
        }
        if self.reject_image {
            return Err("unsupported image".into());
        }
        self.value = format!("image:{}", path.display());
        self.revision += 1;
        self.receipt = Some((self.revision, self.value.clone()));
        if self.foreign_after_write {
            self.value = "external B".into();
            self.revision += 1;
        }
        Ok(true)
    }
}
fn collected(parts: &[DeliveryPart]) -> ClipboardPlan {
    ClipboardPlan {
        parts: parts.to_vec(),
        reference_revision: 1,
    }
}

fn parts() -> Vec<DeliveryPart> {
    vec![
        DeliveryPart::Text("speech before".into()),
        DeliveryPart::Image {
            path: "/owned/copy.png".into(),
            fallback: " /owned/copy.png".into(),
        },
        DeliveryPart::Text(" speech after".into()),
    ]
}
struct Gate(Arc<AtomicBool>);
impl MaterialTarget for Gate {
    fn before(&mut self, _: Boundary) -> Permission {
        if self.0.load(Ordering::Acquire) {
            Permission::Allowed
        } else {
            Permission::Moved
        }
    }
    fn after(&mut self, _: &DeliveryPart) -> Permission {
        self.before(Boundary::Preflight)
    }
}
#[test]
fn replacement_requires_the_original_range_until_dispatch_and_a_caret_afterwards() {
    let position = std::cell::Cell::new(Some((4, 3)));
    let mut target = TargetContinuity::new(
        MaterialBinding::Captured {
            position: position.get(),
            epoch: Some(1),
        },
        |_| Permission::Allowed,
        || position.get(),
        || Some(1),
    );
    assert_eq!(target.before(Boundary::Preflight), Permission::Allowed);
    assert_eq!(target.before(Boundary::Preflight), Permission::Allowed);
    for stale in [None, Some((4, 0)), Some((7, 0)), Some((4, 2)), Some((5, 3))] {
        position.set(stale);
        assert_eq!(target.before(Boundary::Preflight), Permission::Moved);
    }
    let text = DeliveryPart::Text("a".into());
    for invalid in [None, Some((4, 3)), Some((3, 0))] {
        position.set(invalid);
        assert_eq!(target.after(&text), Permission::Moved);
    }
    position.set(Some((5, 0)));
    assert_eq!(target.after(&text), Permission::Allowed);
    assert_eq!(target.before(Boundary::Preflight), Permission::Allowed);
    position.set(Some((4, 3)));
    assert_eq!(target.before(Boundary::Preflight), Permission::Moved);
}

#[test]
fn replacement_can_start_with_text_or_image_and_continue_at_the_new_caret() {
    for start in [0, 1] {
        let mut board = Board::default();
        let cursor = board.cursor.clone();
        *cursor.lock().unwrap() = (4, 30);
        let target = TargetContinuity::new(
            MaterialBinding::Captured {
                position: Some((4, 30)),
                epoch: Some(1),
            },
            |_| Permission::Allowed,
            || Some(*cursor.lock().unwrap()),
            || Some(1),
        );
        assert_eq!(
            material_delivery::deliver(&mut board, &collected(&parts()[start..]), true, target),
            Ok(PasteResult::Sent)
        );
        let expected = ["speech before", "image:/owned/copy.png", " speech after"];
        assert_eq!(board.sent.as_slice(), &expected[start..]);
        assert_eq!(board.value, "original");
    }
}

#[test]
fn moved_selection_at_native_dispatch_restores_or_explicitly_copies_without_sending() {
    for start in [0, 1] {
        for restore in [true, false] {
            for newer in [false, true] {
                let mut board = Board {
                    revision: if newer { 2 } else { 1 },
                    move_at_dispatch: Some((7, 0)),
                    ..Default::default()
                };
                let cursor = board.cursor.clone();
                *cursor.lock().unwrap() = (4, 3);
                let target = TargetContinuity::new(
                    MaterialBinding::Captured {
                        position: Some((4, 3)),
                        epoch: Some(1),
                    },
                    |_| Permission::Allowed,
                    || Some(*cursor.lock().unwrap()),
                    || Some(1),
                );
                let status = material_delivery::deliver(
                    &mut board,
                    &collected(&parts()[start..]),
                    restore,
                    target,
                )
                .unwrap();
                assert!(board.sent.is_empty());
                assert_eq!(board.waits, 0);
                assert_eq!(board.paste_attempts, 1);
                if newer {
                    assert_eq!(status, PasteResult::Failed);
                    assert_eq!(board.value, "original");
                    assert_eq!(board.intents.last(), Some(&WriteIntent::Restore));
                    assert!(!board.intents.contains(&WriteIntent::Explicit));
                } else {
                    assert_eq!(status, PasteResult::Copied);
                    let prefix = if start == 0 { "speech before" } else { "" };
                    assert_eq!(
                        board.value,
                        format!("{prefix} /owned/copy.png speech after")
                    );
                }
                let settled = if newer {
                    WriteIntent::Restore
                } else {
                    WriteIntent::Explicit
                };
                if start == 0 {
                    assert_eq!((board.text_writes, board.image_writes), (2, 0));
                    assert_eq!(board.intents, [WriteIntent::Transient, settled]);
                } else {
                    assert_eq!((board.text_writes, board.image_writes), (1, 1));
                    assert_eq!(board.intents, [settled]);
                }
            }
        }
    }
}

#[test]
fn a_password_or_cancellation_at_dispatch_never_publishes_the_remaining_materials() {
    for reason in [Permission::Secure, Permission::Cancelled] {
        for restore in [false, true] {
            let mut board = Board {
                move_at_dispatch: Some((17, 0)),
                interrupt_image: Some(false),
                ..Default::default()
            };
            let cursor = board.cursor.clone();
            let target = TargetContinuity::new(
                MaterialBinding::Captured {
                    position: None,
                    epoch: Some(0),
                },
                |_| {
                    if cursor.lock().unwrap().0 == 17 {
                        reason
                    } else {
                        Permission::Allowed
                    }
                },
                || None,
                || Some(0),
            );
            let status =
                material_delivery::deliver(&mut board, &collected(&parts()), restore, target)
                    .unwrap();
            assert_ne!(status, PasteResult::Copied);
            assert_eq!(board.value, "original");
            assert!(board.sent.is_empty());
            assert_eq!(
                board.intents,
                [WriteIntent::Transient, WriteIntent::Restore]
            );
        }
    }
}

#[test]
fn a_refused_first_dispatch_keeps_one_complete_manual_copy_even_with_restore_enabled() {
    for restore in [false, true] {
        let mut board = Board {
            reject_text: true,
            ..Default::default()
        };
        let gate = Gate(board.target.clone());
        assert_eq!(
            material_delivery::deliver(&mut board, &collected(&parts()), restore, gate),
            Ok(PasteResult::Copied)
        );
        assert!(board.sent.is_empty());
        assert_eq!(board.value, "speech before /owned/copy.png speech after");
        assert_eq!(
            board.intents,
            [WriteIntent::Transient, WriteIntent::Explicit]
        );
        assert_eq!(board.image_writes, 0);
    }
}

#[test]
fn first_image_refusal_copies_one_verified_transcript_without_another_shortcut() {
    for rejected_format in [true, false] {
        for replaced in [true, false] {
            let mut board = Board {
                reject_image: rejected_format,
                image_not_sent: true,
                reject_text: true,
                foreign_on_copy: replaced,
                ..Default::default()
            };
            let gate = Gate(board.target.clone());
            let status =
                material_delivery::deliver(&mut board, &collected(&parts()[1..]), true, gate)
                    .unwrap();
            assert_eq!(board.paste_attempts, usize::from(!rejected_format));
            assert!(board.sent.is_empty());
            assert_eq!((board.image_writes, board.text_writes), (1, 1));
            assert_eq!(board.intents, [WriteIntent::Explicit]);
            if replaced {
                assert!(status.outcome().is_err());
                assert_eq!(board.value, "external B");
            } else {
                assert_eq!(status.outcome().unwrap(), InsertOutcome::CopiedFallback);
                assert_eq!(board.value, " /owned/copy.png speech after");
            }
        }
    }
}

#[test]
fn newer_copy_during_recognition_is_restored_even_when_normal_restore_is_disabled() {
    for refused in [true, false] {
        let mut board = Board {
            revision: 2,
            value: "new user copy".into(),
            reject_text: refused,
            ..Default::default()
        };
        let gate = Gate(board.target.clone());
        let status =
            material_delivery::deliver(&mut board, &collected(&parts()), false, gate).unwrap();
        assert_eq!(board.value, "new user copy");
        assert_eq!(board.intents.last(), Some(&WriteIntent::Restore));
        assert!(!board.intents.contains(&WriteIntent::Explicit));
        if refused {
            assert!(board.sent.is_empty());
            assert!(status.outcome().is_err());
        } else {
            assert_eq!(
                board.sent,
                ["speech before", "image:/owned/copy.png", " speech after"]
            );
            assert_eq!(status, PasteResult::Sent);
        }
    }
}

#[test]
fn uncertain_send_does_not_restore_over_a_new_copy() {
    let mut board = Board {
        unknown: Some(1),
        external: true,
        ..Default::default()
    };
    let gate = Gate(board.target.clone());
    assert_eq!(
        material_delivery::deliver(&mut board, &collected(&parts()), true, gate),
        Err(material_delivery::Interrupted {
            dispatched: 0,
            uncertain: true,
            unsent: 2
        })
    );
    assert_eq!(board.sent, ["speech before"]);
    assert_eq!(board.waits, 1);
    assert_eq!(board.intents, [WriteIntent::Transient]);
    assert_eq!(board.value, "new user copy");
}

#[test]
fn uncertain_text_waits_for_consumption_or_leaves_restore_to_the_final_lease() {
    use openless_core::text_delivery::lease::ClipboardSnapshot;

    for end in [1, 3] {
        let mut board = Board {
            unknown: Some(1),
            defer: true,
            ..Default::default()
        };
        let gate = Gate(board.target.clone());
        assert_eq!(
            material_delivery::deliver(&mut board, &collected(&parts()[..end]), true, gate),
            Err(material_delivery::Interrupted {
                dispatched: 0,
                uncertain: true,
                unsent: end - 1
            })
        );
        assert_eq!(board.sent, ["speech before"]);
        if end == 1 {
            let lease = board.lease.unwrap();
            assert_eq!(lease.receipt_revision, board.revision);
            assert_eq!(
                lease.restore,
                Some(ClipboardSnapshot::Text("original".into()))
            );
            assert_eq!(board.waits, 0);
            assert_eq!(board.value, "speech before");
        } else {
            assert!(board.lease.is_none());
            assert_eq!(board.waits, 1);
            assert_eq!(board.value, "original");
        }
    }
}

#[test]
fn the_original_editor_is_bound_until_the_first_material_has_replaced_its_selection() {
    use openless_core::text_delivery::Destination;
    for (initial, current, same_text) in [
        ((4, 0), (9, 0), true),
        ((4, 0), (1, 0), true),
        ((4, 0), (4, 0), true),
        ((4, 3), (4, 3), false),
        ((4, 3), (4, 3), true),
    ] {
        for newer in [false, true] {
            let mut board = Board {
                revision: if newer { 2 } else { 1 },
                ..Default::default()
            };
            *board.cursor.lock().unwrap() = current;
            let cursor = board.cursor.clone();
            let identity = board.cursor.clone();
            let binding =
                MaterialBinding::for_destination(Destination::Editor, || Some(initial), Some(1));
            let target = TargetContinuity::new(
                binding,
                |phase| match phase {
                    EditPhase::Original if same_text && *identity.lock().unwrap() == current => {
                        Permission::Allowed
                    }
                    EditPhase::Original => Permission::Moved,
                    EditPhase::Continuation => Permission::Allowed,
                },
                || Some(*cursor.lock().unwrap()),
                || Some(1),
            );
            let result = material_delivery::deliver(&mut board, &collected(&parts()), true, target);
            if current == initial && same_text {
                assert_eq!(result, Ok(PasteResult::Sent));
                assert_eq!(
                    board.sent,
                    ["speech before", "image:/owned/copy.png", " speech after"]
                );
            } else if !newer {
                assert_eq!(result, Ok(PasteResult::Copied));
                assert_eq!(board.paste_attempts, 0);
                assert!(board.sent.is_empty());
                assert_eq!(board.intents, [WriteIntent::Explicit]);
                assert_eq!(board.value, "speech before /owned/copy.png speech after");
                continue;
            } else {
                assert_eq!(result, Ok(PasteResult::Skipped));
                assert!(board.sent.is_empty());
                assert!(board.intents.is_empty());
            }
            assert_eq!(board.value, "original");
        }
    }
}

#[test]
fn the_first_material_follows_the_cursor_until_dispatch_then_rejects_navigation() {
    use openless_core::text_delivery::Destination;
    for destination in [Destination::Cursor, Destination::Terminal] {
        let mut board = Board::default();
        let activity = board.activity.clone();
        let binding = MaterialBinding::for_destination(
            destination,
            || panic!("no prior caret check"),
            Some(0),
        );
        let target = TargetContinuity::new(
            binding,
            |_| Permission::Allowed,
            || panic!("do not pin the previous position"),
            || Some(activity.load(Ordering::Acquire)),
        );
        activity.store(1, Ordering::Release);
        board.navigate_after = Some(1);
        assert_eq!(
            material_delivery::deliver(&mut board, &collected(&parts()), true, target),
            Err(material_delivery::Interrupted {
                dispatched: 1,
                uncertain: false,
                unsent: 2
            })
        );
        assert_eq!(board.sent, ["speech before"]);
        assert_eq!(board.value, "original");
    }
}

#[test]
fn live_materials_still_obey_cancellation_and_secure_input_at_dispatch() {
    for reason in [Permission::Cancelled, Permission::Secure] {
        let active = std::cell::Cell::new(Permission::Allowed);
        let mut target = TargetContinuity::new(
            MaterialBinding::AtDispatch,
            |_| active.get(),
            || panic!("no previous field check"),
            || Some(42),
        );
        assert_eq!(target.before(Boundary::Preflight), Permission::Allowed);
        active.set(reason);
        assert_eq!(target.before(Boundary::Dispatch), reason);
    }
}

#[test]
fn captured_epoch_cannot_be_replaced_by_input_during_material_setup() {
    let mut board = Board {
        revision: 2,
        ..Default::default()
    };
    let original = board.value.clone();
    let target = TargetContinuity::new(
        MaterialBinding::Captured {
            position: Some((0, 0)),
            epoch: Some(9),
        },
        |_| Permission::Allowed,
        || Some((0, 0)),
        || Some(10),
    );
    assert_eq!(
        material_delivery::deliver(&mut board, &collected(&parts()), true, target),
        Ok(PasteResult::Skipped)
    );
    assert!(board.sent.is_empty());
    assert_eq!(board.value, original);
    assert_eq!(
        (board.paste_attempts, board.text_writes, board.image_writes),
        (0, 0, 0)
    );
}

#[test]
fn native_image_dispatch_omits_local_path_when_pasted_and_falls_back_when_rejected() {
    let mut board = Board::default();
    let cursor = board.cursor.clone();
    let continuity = TargetContinuity::new(
        MaterialBinding::Captured {
            position: Some((0, 0)),
            epoch: Some(0),
        },
        |_| Permission::Allowed,
        || Some(*cursor.lock().unwrap()),
        || Some(0),
    );
    assert_eq!(
        material_delivery::deliver(&mut board, &collected(&parts()), true, continuity),
        Ok(PasteResult::Sent)
    );
    assert_eq!(
        board.sent,
        ["speech before", "image:/owned/copy.png", " speech after"]
    );
    assert_eq!(board.value, "original");
    let mut unsupported = Board {
        reject_image: true,
        ..Default::default()
    };
    let gate = Gate(unsupported.target.clone());
    assert_eq!(
        material_delivery::deliver(&mut unsupported, &collected(&parts()), false, gate),
        Ok(PasteResult::Sent)
    );
    assert_eq!(
        unsupported.sent,
        ["speech before", " /owned/copy.png", " speech after"]
    );
}
#[test]
fn unknown_dispatch_new_user_copy_or_target_change_never_replays_or_writes_remaining_parts() {
    let mut unknown = Board {
        unknown: Some(2),
        ..Default::default()
    };
    let gate = Gate(unknown.target.clone());
    assert_eq!(
        material_delivery::deliver(&mut unknown, &collected(&parts()), true, gate),
        Err(material_delivery::Interrupted {
            dispatched: 1,
            uncertain: true,
            unsent: 1
        })
    );
    assert_eq!(unknown.sent.len(), 2);
    assert_eq!(unknown.waits, 2);
    assert_eq!(unknown.value, "original");
    assert_eq!(
        unknown.intents,
        [WriteIntent::Transient, WriteIntent::Restore]
    );
    let mut external = Board {
        external: true,
        ..Default::default()
    };
    let gate = Gate(external.target.clone());
    material_delivery::deliver(&mut external, &collected(&parts()), true, gate).unwrap_err();
    assert_eq!(external.sent, ["speech before"]);
    assert_eq!(external.value, "new user copy");
    let mut moved = Board {
        change_target: true,
        ..Default::default()
    };
    let target = moved.target.clone();
    material_delivery::deliver(&mut moved, &collected(&parts()), true, Gate(target)).unwrap_err();
    assert_eq!(moved.sent, ["speech before"]);
    assert_eq!(moved.value, "original");
}
#[test]
#[allow(non_snake_case)]
fn write_receipt_never_adopts_external_B_and_definite_image_not_sent_keeps_path() {
    let mut replaced = Board {
        foreign_after_write: true,
        ..Default::default()
    };
    let gate = Gate(replaced.target.clone());
    assert_eq!(
        material_delivery::deliver(&mut replaced, &collected(&parts()), false, gate),
        Ok(PasteResult::Skipped)
    );
    assert!(replaced.sent.is_empty());
    assert_eq!(replaced.value, "external B");
    let mut image_replaced = Board {
        foreign_after_write: true,
        ..Default::default()
    };
    let gate = Gate(image_replaced.target.clone());
    let image_first = vec![
        DeliveryPart::Image {
            path: "/owned/copy.png".into(),
            fallback: "/owned/copy.png".into(),
        },
        DeliveryPart::Text(" after".into()),
    ];
    material_delivery::deliver(&mut image_replaced, &collected(&image_first), false, gate).unwrap();
    assert!(image_replaced.sent.is_empty());
    assert_eq!(image_replaced.value, "external B");
    let mut rejected = Board {
        image_not_sent: true,
        ..Default::default()
    };
    let gate = Gate(rejected.target.clone());
    material_delivery::deliver(&mut rejected, &collected(&parts()), false, gate).unwrap();
    assert_eq!(
        rejected.sent,
        ["speech before", " /owned/copy.png", " speech after"]
    );
}
#[test]
fn same_control_user_reselection_stops_segments_and_copies_only_remaining_text() {
    let mut board = Board {
        reselect_after: Some(1),
        ..Default::default()
    };
    let cursor = board.cursor.clone();
    let target = TargetContinuity::new(
        MaterialBinding::Captured {
            position: Some((0, 0)),
            epoch: Some(0),
        },
        |_| Permission::Allowed,
        || Some(*cursor.lock().unwrap()),
        || Some(0),
    );
    material_delivery::deliver(&mut board, &collected(&parts()), false, target).unwrap_err();
    assert_eq!(board.sent, ["speech before"]);
    assert_eq!(board.value, " /owned/copy.png speech after");
    assert!(!board.value.contains("speech before"));
}
#[test]
fn physical_navigation_cannot_masquerade_as_a_one_unit_image_advance() {
    let mut board = Board {
        navigate_after: Some(2),
        ..Default::default()
    };
    let cursor = board.cursor.clone();
    let activity = board.activity.clone();
    let target = TargetContinuity::new(
        MaterialBinding::Captured {
            position: Some((0, 0)),
            epoch: Some(activity.load(Ordering::Acquire)),
        },
        |_| Permission::Allowed,
        || Some(*cursor.lock().unwrap()),
        || Some(activity.load(Ordering::Acquire)),
    );
    material_delivery::deliver(&mut board, &collected(&parts()), false, target).unwrap_err();
    assert_eq!(board.sent, ["speech before", "image:/owned/copy.png"]);
    assert_eq!(board.value, " speech after");
}
#[test]
fn unobservable_browser_caret_delivers_image_without_extra_text_and_respects_input_activity() {
    let short_parts = vec![
        DeliveryPart::Text("看这张图".into()),
        DeliveryPart::Image {
            path: "/Users/demo/openless/copy/copy1.png".into(),
            fallback: " file:///Users/demo/openless/copy/copy1.png".into(),
        },
        DeliveryPart::Text(" 谢谢".into()),
    ];
    let mut board = Board::default();
    let continuity = TargetContinuity::new(
        MaterialBinding::Captured {
            position: None,
            epoch: Some(0),
        },
        |_| Permission::Allowed,
        || None,
        || Some(0),
    );
    assert_eq!(
        material_delivery::deliver(&mut board, &collected(&short_parts), true, continuity),
        Ok(PasteResult::Sent)
    );
    assert_eq!(
        board.sent,
        [
            "看这张图",
            "image:/Users/demo/openless/copy/copy1.png",
            " 谢谢"
        ]
    );
    assert!(!board.sent.iter().any(|s| s.contains("file:///")));

    let mut rejected = Board {
        image_not_sent: true,
        ..Default::default()
    };
    let continuity = TargetContinuity::new(
        MaterialBinding::Captured {
            position: None,
            epoch: Some(0),
        },
        |_| Permission::Allowed,
        || None,
        || Some(0),
    );
    assert_eq!(
        material_delivery::deliver(&mut rejected, &collected(&short_parts), false, continuity),
        Ok(PasteResult::Sent)
    );
    assert_eq!(
        rejected.sent,
        [
            "看这张图",
            " file:///Users/demo/openless/copy/copy1.png",
            " 谢谢"
        ]
    );

    let mut navigated = Board {
        navigate_after: Some(2),
        ..Default::default()
    };
    let activity = navigated.activity.clone();
    let continuity = TargetContinuity::new(
        MaterialBinding::Captured {
            position: None,
            epoch: Some(activity.load(Ordering::Acquire)),
        },
        |_| Permission::Allowed,
        || None,
        || Some(activity.load(Ordering::Acquire)),
    );
    assert_eq!(
        material_delivery::deliver(&mut navigated, &collected(&short_parts), false, continuity),
        Err(material_delivery::Interrupted {
            dispatched: 2,
            uncertain: false,
            unsent: 1
        })
    );
    assert_eq!(
        navigated.sent,
        ["看这张图", "image:/Users/demo/openless/copy/copy1.png"]
    );
    assert_eq!(navigated.value, " 谢谢");
}

#[test]
fn rich_editor_caret_normalization_and_transient_none_deliver_all_segments() {
    let mut board = Board::default();
    // Advance the simulated editor when the board consumes a paste,
    // independent of how often preflight inspects the original caret.
    let cursor = board.cursor.clone();
    let mut positions =
        std::collections::VecDeque::from([Some((12, 0)), Some((12, 0)), Some((14, 0)), None, None]);
    let target = TargetContinuity::new(
        MaterialBinding::Captured {
            position: Some((0, 0)),
            epoch: Some(0),
        },
        |_| Permission::Allowed,
        move || {
            let current = *cursor.lock().unwrap();
            if current == (0, 0) {
                Some(current)
            } else {
                positions.pop_front().flatten()
            }
        },
        || Some(0),
    );
    assert_eq!(
        material_delivery::deliver(&mut board, &collected(&parts()), false, target),
        Ok(PasteResult::Sent)
    );
    assert_eq!(
        board.sent,
        ["speech before", "image:/owned/copy.png", " speech after"]
    );
}

#[test]
fn missing_monitor_uses_path_only_and_unknown_text_recovers_only_following_segments() {
    let mut board = Board::default();
    let cursor = board.cursor.clone();
    let target = TargetContinuity::new(
        MaterialBinding::Captured {
            position: Some((0, 0)),
            epoch: None,
        },
        |_| Permission::Allowed,
        || Some(*cursor.lock().unwrap()),
        || None,
    );
    material_delivery::deliver(&mut board, &collected(&parts()), false, target).unwrap();
    assert_eq!(
        board.sent,
        ["speech before", " /owned/copy.png", " speech after"]
    );
    let cursor = Arc::new(Mutex::new((5, 0)));
    let read = cursor.clone();
    let mut target = TargetContinuity::new(
        MaterialBinding::Captured {
            position: Some((5, 0)),
            epoch: None,
        },
        |_| Permission::Allowed,
        || Some(*read.lock().unwrap()),
        || None,
    );
    assert_eq!(
        target.after(&DeliveryPart::Image {
            path: "/owned/x.png".into(),
            fallback: "/owned/x.png".into()
        }),
        Permission::Moved
    );
    *cursor.lock().unwrap() = (6, 0);
    assert_eq!(
        target.after(&DeliveryPart::Image {
            path: "/owned/x.png".into(),
            fallback: "/owned/x.png".into()
        }),
        Permission::Moved
    );
    let mut unknown = Board {
        unknown: Some(1),
        ..Default::default()
    };
    let gate = Gate(unknown.target.clone());
    material_delivery::deliver(&mut unknown, &collected(&parts()), false, gate).unwrap_err();
    assert_eq!(unknown.sent, ["speech before"]);
    assert_eq!(unknown.value, " /owned/copy.png speech after");
    assert!(!unknown.value.contains("speech before"));
}

use futures_util::future::BoxFuture;
use openless_core::testing::{FixtureDictationEngine, RecordingHostActions};
use openless_core::{
    BackendConfig, BackendDependencies, BackendError, BackendErrorCode, BackendEventKind,
    DictationContext, DictationEngine, DictationPhase, EngineFailure, EngineProgressSink,
    EngineResult, HistoryInsertStatus, InMemoryCredentialStore, InsertOutcome, InsertWriteResult,
    OpenLessBackend, SessionId, TextInserter, TextInsertionSession, TokioTaskSpawner,
};

const ENRICHED: &str = "speech before\n/owned/copy.png speech after";

fn target_unavailable() -> BackendError {
    BackendError::new(
        BackendErrorCode::Platform,
        "original text insertion target is unavailable",
    )
}

#[derive(Clone)]
struct FinalMaterialInserter {
    board: Arc<Mutex<Board>>,
    activation_succeeds: bool,
    cancellation: Option<std::sync::mpsc::Sender<()>>,
    retains_cleanup: bool,
    calls: Arc<Mutex<Vec<&'static str>>>,
}

impl TextInserter for FinalMaterialInserter {
    fn enrich_dictation_text(&self, _: SessionId, text: String, _: u64) -> String {
        assert_eq!(text, "speech before");
        ENRICHED.into()
    }

    fn begin(
        &self,
        _: SessionId,
        _: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<Arc<dyn TextInsertionSession>, BackendError>> {
        let session = self.clone();
        Box::pin(async move { Ok(Arc::new(session) as Arc<dyn TextInsertionSession>) })
    }
}

impl TextInsertionSession for FinalMaterialInserter {
    fn request_cancel(&self) {
        if let Some(cancel) = &self.cancellation {
            cancel.send(()).unwrap();
        }
    }

    fn retains_cleanup_on_terminal_error(&self) -> bool {
        self.retains_cleanup
    }

    fn supports_streaming(&self) -> bool {
        false
    }

    fn write(&self, _: String) -> BoxFuture<'static, Result<InsertWriteResult, BackendError>> {
        panic!("image material sessions must not stream into the destination");
    }

    fn copy(&self, text: String) -> BoxFuture<'static, Result<(), BackendError>> {
        self.calls.lock().unwrap().push("copy");
        let board = self.board.clone();
        Box::pin(async move {
            board
                .lock()
                .unwrap()
                .write_text(&text, None, WriteIntent::Explicit)
                .map(|written| assert!(written))
                .map_err(|e| BackendError::new(BackendErrorCode::Platform, e))
        })
    }

    fn finish(&self, text: String) -> BoxFuture<'static, Result<InsertOutcome, BackendError>> {
        let session = self.clone();
        Box::pin(async move {
            assert_eq!(text, ENRICHED);
            let prepared =
                material_delivery::image_plan(parts()).expect("fixture contains an image");
            session.calls.lock().unwrap().push("activate");
            if !session.activation_succeeds {
                return Err(target_unavailable());
            }
            session.calls.lock().unwrap().push("transaction");
            let result = tokio::task::spawn_blocking(move || {
                let mut board = session.board.lock().unwrap();
                let gate = Gate(board.target.clone());
                material_delivery::deliver(&mut *board, &collected(&prepared), true, gate)
            })
            .await
            .unwrap();
            let result = result?;
            assert_eq!(result, PasteResult::Sent);
            result.outcome()
        })
    }

    fn cancel(&self) -> BoxFuture<'static, Result<(), BackendError>> {
        self.calls.lock().unwrap().push("cancel");
        Box::pin(async { Ok(()) })
    }
}

struct CopyDuringProcessing {
    engine: FixtureDictationEngine,
    board: Arc<Mutex<Board>>,
}

impl DictationEngine for CopyDuringProcessing {
    fn start(
        &self,
        id: SessionId,
        context: Arc<DictationContext>,
        progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        self.engine.start(id, context, progress)
    }

    fn finish(
        &self,
        id: SessionId,
        progress: Arc<dyn EngineProgressSink>,
    ) -> BoxFuture<'static, Result<EngineResult, EngineFailure>> {
        let result = self.engine.finish(id, progress);
        let board = self.board.clone();
        Box::pin(async move {
            {
                let mut board = board.lock().unwrap();
                board.value = "external B".into();
                board.revision += 1;
                board.receipt = None;
            }
            result.await
        })
    }

    fn update_context(
        &self,
        id: SessionId,
        context: Arc<DictationContext>,
    ) -> BoxFuture<'static, Result<(), BackendError>> {
        self.engine.update_context(id, context)
    }
    fn feed_audio(&self, id: SessionId, pcm: &[u8]) -> Result<(), BackendError> {
        self.engine.feed_audio(id, pcm)
    }
    fn cancel(&self, id: SessionId) -> BoxFuture<'static, Result<(), BackendError>> {
        self.engine.cancel(id)
    }
}

#[tokio::test]
async fn upstream_activation_failure_preserves_new_copy_and_full_failed_history() {
    openless_adapters_storage::filesystem::install();
    for retains_cleanup in [false, true] {
        check_delivery_failure(retains_cleanup, false, false).await;
    }
}

#[tokio::test]
async fn interrupted_material_paste_retains_whole_failed_history_without_completed_or_replay() {
    openless_adapters_storage::filesystem::install();
    check_delivery_failure(true, true, false).await;
}

#[tokio::test]
async fn cancellation_mid_material_paste_signals_native_before_join_and_stops_remaining_segments() {
    openless_adapters_storage::filesystem::install();
    check_delivery_failure(false, true, true).await;
}

async fn check_delivery_failure(retains_cleanup: bool, interrupt: bool, cancel: bool) {
    let data = tempfile::tempdir().unwrap();
    let started = Arc::new(tokio::sync::Notify::new());
    let (signal, receive) = std::sync::mpsc::channel();
    let board = Arc::new(Mutex::new(Board {
        during_paste: cancel.then_some((started.clone(), receive)),
        change_target: interrupt && !cancel,
        ..Default::default()
    }));
    let calls = Arc::new(Mutex::new(Vec::new()));
    let backend = OpenLessBackend::new(
        BackendConfig {
            data_dir: data.path().into(),
            ..Default::default()
        },
        BackendDependencies {
            host_actions: Arc::new(RecordingHostActions::default()),
            text_inserter: Arc::new(FinalMaterialInserter {
                board: board.clone(),
                activation_succeeds: interrupt,
                cancellation: cancel.then_some(signal),
                retains_cleanup,
                calls: calls.clone(),
            }),
            dictation_engine: Arc::new(CopyDuringProcessing {
                engine: FixtureDictationEngine::successful("raw speech", "speech before"),
                board: board.clone(),
            }),
            task_spawner: Arc::new(TokioTaskSpawner),
            credential_store: Arc::new(InMemoryCredentialStore::default()),
            voice_activation_runtime: None,
            services: openless_core::BackendServices::unsupported(),
            local_asr_runtime: None,
            selection_runtime: None,
            selection_polisher: None,
            qa_runtime: None,
            marketplace_config: None,
            github_identity: Default::default(),
            mobile_product_whitelist: false,
        },
    )
    .unwrap();
    let mut prefs = backend.get_preferences();
    prefs.dictation_references_enabled = true;
    backend
        .update_settings(
            prefs,
            openless_core::SettingsUpdateOptions::STRICT,
            &openless_core::NoopSettingsRuntime,
        )
        .unwrap();
    backend.start().await.unwrap();
    let mut events = backend.subscribe();
    let id = backend.start_dictation().await.unwrap();
    if cancel {
        let (stop, cancellation) = tokio::join!(backend.stop_dictation_session(id), async {
            tokio::time::timeout(std::time::Duration::from_secs(3), started.notified())
                .await
                .unwrap();
            backend.cancel_dictation(Some(id)).await
        });
        assert_eq!(stop.unwrap_err().code, BackendErrorCode::Cancelled);
        if let Err(error) = cancellation {
            assert_eq!(error.code, BackendErrorCode::OutcomeUnknown);
        }
        assert_eq!(board.lock().unwrap().sent, ["speech before"]);
        assert_eq!(board.lock().unwrap().waits, 1);
        assert_eq!(board.lock().unwrap().value, "external B");
        assert_eq!(*calls.lock().unwrap(), ["activate", "transaction"]);
        while let Ok(event) = events.try_recv() {
            assert!(!matches!(
                event.kind,
                BackendEventKind::DictationCompleted(_)
            ));
        }
        backend.shutdown().await.unwrap();
        return;
    }
    let error = backend.stop_dictation().await.unwrap_err();
    if interrupt {
        assert_eq!(error.code, BackendErrorCode::OutcomeUnknown);
        assert!(error.message.contains("unsent=2"));
    } else {
        assert_eq!(error, target_unavailable());
    }
    assert_eq!(backend.snapshot().dictation.phase, DictationPhase::Idle);
    let expected_calls = if interrupt {
        vec!["activate", "transaction"]
    } else if retains_cleanup {
        vec!["activate", "cancel"]
    } else {
        vec!["activate"]
    };
    assert_eq!(*calls.lock().unwrap(), expected_calls);
    {
        let board = board.lock().unwrap();
        assert_eq!(board.value, "external B");
        if interrupt {
            assert_eq!(board.sent, ["speech before"]);
        } else {
            assert_eq!(board.revision, 2);
            assert_eq!((board.text_writes, board.image_writes), (0, 0));
            assert!(board.sent.is_empty());
        }
    }
    let history = backend.list_history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].raw_transcript, "raw speech");
    assert_eq!(history[0].final_text, ENRICHED);
    assert_eq!(history[0].insert_status, HistoryInsertStatus::Failed);
    assert_eq!(
        history[0].error_code.as_deref(),
        Some(if interrupt {
            "insertOutcomeUnknown"
        } else {
            "insertFailed"
        })
    );
    loop {
        match events.try_recv() {
            Ok(event) => assert!(!matches!(
                event.kind,
                BackendEventKind::InsertFallback(_) | BackendEventKind::DictationCompleted(_)
            )),
            Err(openless_core::EventRecvError::Empty) => break,
            Err(error) => panic!("unexpected event loss: {error}"),
        }
    }
    backend.shutdown().await.unwrap();
}

#[tokio::test]
async fn upstream_successful_activation_reaches_ordered_transaction() {
    let board = Arc::new(Mutex::new(Board {
        value: "external B".into(),
        ..Default::default()
    }));
    let calls = Arc::new(Mutex::new(Vec::new()));
    let session = FinalMaterialInserter {
        board: board.clone(),
        activation_succeeds: true,
        cancellation: None,
        retains_cleanup: false,
        calls: calls.clone(),
    };
    assert_eq!(
        session.finish(ENRICHED.into()).await.unwrap(),
        InsertOutcome::PasteSent
    );
    assert_eq!(*calls.lock().unwrap(), ["activate", "transaction"]);
    let board = board.lock().unwrap();
    assert_eq!(
        board.sent,
        ["speech before", "image:/owned/copy.png", " speech after"]
    );
    assert_eq!(board.value, "external B");
}

#[test]
fn text_only_final_plan_keeps_the_existing_ordinary_insertion_path() {
    let plan =
        material_delivery::image_plan(vec![DeliveryPart::Text("ordinary transcript".into())]);
    assert!(
        plan.is_none(),
        "text-only input must not activate the material route"
    );
}

#[test]
fn switching_to_sibling_window_of_same_process_blocks_text_and_image_delivery() {
    for newer in [false, true] {
        let mut board = Board {
            revision: if newer { 2 } else { 1 },
            ..Default::default()
        };
        let captured_pid = 4242i32;
        let captured_window = 1001u32;
        let current_pid = captured_pid;
        let current_window = 2002u32;
        let continuity = TargetContinuity::new(
            MaterialBinding::Captured {
                position: Some((0, 0)),
                epoch: Some(0),
            },
            move |_| {
                if current_pid == captured_pid && current_window == captured_window {
                    Permission::Allowed
                } else {
                    Permission::Moved
                }
            },
            || Some((0, 0)),
            || Some(0),
        );
        let status = material_delivery::deliver(&mut board, &collected(&parts()), true, continuity);
        assert_eq!(board.paste_attempts, 0);
        assert!(
            board.sent.is_empty(),
            "neither text nor image may paste into Window B"
        );
        if newer {
            assert_eq!(status.unwrap(), PasteResult::Skipped);
            assert_eq!((board.text_writes, board.image_writes), (0, 0));
            assert_eq!(board.value, "original");
        } else {
            assert_eq!(status.unwrap(), PasteResult::Copied);
            assert_eq!((board.text_writes, board.image_writes), (1, 0));
            assert_eq!(board.intents, [WriteIntent::Explicit]);
            assert_eq!(board.value, "speech before /owned/copy.png speech after");
        }
    }
}

#[test]
fn material_delivery_protects_non_text_empty_busy_and_skips_backup_without_restore() {
    use openless_core::text_delivery::lease::ClipboardSnapshot;

    struct GuardedMaterialBoard {
        session: clipboard_delivery::ClipboardSession,
        snapshot: ClipboardSnapshot,
        revision: Option<u64>,
        backup_error: bool,
        backup_calls: usize,
        clears: usize,
        text_writes: usize,
        image_writes: usize,
        sent: Vec<String>,
        receipt: Option<u64>,
        external_before_image: bool,
    }

    impl Default for GuardedMaterialBoard {
        fn default() -> Self {
            Self {
                session: Default::default(),
                snapshot: ClipboardSnapshot::Text("orig".into()),
                revision: Some(1),
                backup_error: false,
                backup_calls: 0,
                clears: 0,
                text_writes: 0,
                image_writes: 0,
                sent: Vec::new(),
                receipt: None,
                external_before_image: false,
            }
        }
    }

    impl ClipboardDelivery for GuardedMaterialBoard {
        fn session(&self) -> clipboard_delivery::ClipboardSession {
            self.session.clone()
        }
        fn text(&mut self) -> Result<Option<String>, String> {
            match &self.snapshot {
                ClipboardSnapshot::Text(t) => Ok(Some(t.clone())),
                _ => Ok(None),
            }
        }
        fn backup_snapshot(&mut self) -> Result<(ClipboardSnapshot, Option<u64>), String> {
            self.backup_calls += 1;
            if self.backup_error {
                return Err("clipboard occupied".into());
            }
            Ok((self.snapshot.clone(), self.revision))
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
            self.snapshot = ClipboardSnapshot::Text(text.into());
            self.text_writes += 1;
            self.revision = self.revision.map(|r| r + 1);
            self.receipt = self.revision;
            Ok(true)
        }
        fn clear_if_revision(&mut self, expected: u64) -> Result<bool, String> {
            if self.revision != Some(expected) {
                return Ok(false);
            }
            self.snapshot = ClipboardSnapshot::Empty;
            self.clears += 1;
            self.revision = self.revision.map(|r| r + 1);
            self.receipt = self.revision;
            Ok(true)
        }
        fn sequence(&self) -> Option<u64> {
            self.revision
        }
        fn owned_sequence(&self) -> Option<u64> {
            self.receipt
        }
        fn owns_write(&mut self, receipt: Option<u64>) -> bool {
            receipt.is_some() && self.receipt == receipt && self.revision == receipt
        }
        fn paste(&mut self, current: impl FnOnce(&mut Self) -> bool) -> Result<(), DispatchError> {
            if !current(self) {
                return Err(DispatchError::NotSent);
            }
            match &self.snapshot {
                ClipboardSnapshot::Text(t) => self.sent.push(t.clone()),
                ClipboardSnapshot::NonText => self.sent.push("image".into()),
                ClipboardSnapshot::Items(_) => unreachable!(),
                ClipboardSnapshot::Empty => self.sent.push(String::new()),
            }
            Ok(())
        }
        fn wait_for_consumption(&mut self) {
            if self.external_before_image && self.sent.len() == 1 {
                self.snapshot = ClipboardSnapshot::Text("user copied mid-flight".into());
                self.revision = self.revision.map(|r| r + 1);
            }
        }
    }

    impl MaterialClipboard for GuardedMaterialBoard {
        fn write_image(&mut self, _path: &Path, expected: Option<u64>) -> Result<bool, String> {
            if expected.is_some() && self.sequence() != expected {
                return Ok(false);
            }
            self.snapshot = ClipboardSnapshot::NonText;
            self.image_writes += 1;
            self.revision = self.revision.map(|r| r + 1);
            self.receipt = self.revision;
            Ok(true)
        }
    }

    let ok_gate = || Gate(Arc::new(AtomicBool::new(true)));

    // 1. NonText clipboard preserved untouched and fails explicitly when restore == true.
    let mut non_text = GuardedMaterialBoard {
        snapshot: ClipboardSnapshot::NonText,
        ..Default::default()
    };
    let result =
        material_delivery::deliver(&mut non_text, &collected(&parts()), true, ok_gate()).unwrap();
    assert_eq!(result.status(), InsertStatus::Failed);
    assert_eq!(result, PasteResult::Protected);
    assert_eq!(
        result.outcome().unwrap_err().message,
        "insert_clipboard_protected"
    );
    assert_eq!(non_text.snapshot, ClipboardSnapshot::NonText);
    assert_eq!((non_text.text_writes, non_text.image_writes), (0, 0));
    assert!(non_text.sent.is_empty());

    // 2. Backup failure fails explicitly instead of swallowing error and clobbering clipboard.
    let mut busy = GuardedMaterialBoard {
        backup_error: true,
        ..Default::default()
    };
    let result =
        material_delivery::deliver(&mut busy, &collected(&parts()), true, ok_gate()).unwrap();
    assert_eq!(result.status(), InsertStatus::Failed);
    assert_eq!(result, PasteResult::Protected);
    assert_eq!(
        result.outcome().unwrap_err().message,
        "insert_clipboard_protected"
    );
    assert_eq!((busy.text_writes, busy.image_writes), (0, 0));

    // 3. restore == false skips backup even when clipboard has NonText or backup would error.
    let mut no_restore = GuardedMaterialBoard {
        snapshot: ClipboardSnapshot::NonText,
        backup_error: true,
        ..Default::default()
    };
    assert_eq!(
        material_delivery::deliver(&mut no_restore, &collected(&parts()), false, ok_gate()),
        Ok(PasteResult::Sent)
    );
    assert_eq!(no_restore.backup_calls, 0);
    assert_eq!(no_restore.sent.len(), 3);

    // 4. Empty clipboard restores cleanly via clear_if_revision.
    let mut empty = GuardedMaterialBoard {
        snapshot: ClipboardSnapshot::Empty,
        ..Default::default()
    };
    assert_eq!(
        material_delivery::deliver(&mut empty, &collected(&parts()), true, ok_gate()),
        Ok(PasteResult::Sent)
    );
    assert_eq!(empty.snapshot, ClipboardSnapshot::Empty);
    assert_eq!(empty.clears, 1);

    // 5. External user copy before image part stops delivery without overwriting user's clipboard.
    let mut mid_flight = GuardedMaterialBoard {
        external_before_image: true,
        ..Default::default()
    };
    assert_eq!(
        material_delivery::deliver(&mut mid_flight, &collected(&parts()), false, ok_gate()),
        Err(material_delivery::Interrupted {
            dispatched: 1,
            uncertain: false,
            unsent: 2
        })
    );
    assert_eq!(mid_flight.image_writes, 0);
    assert_eq!(
        mid_flight.snapshot,
        ClipboardSnapshot::Text("user copied mid-flight".into())
    );
}

#[test]
fn interrupted_second_part_preserves_original_or_newer_copy_for_both_preferences() {
    for restore in [false, true] {
        for race in [false, true] {
            let mut board = Board {
                interrupt_image: Some(race),
                ..Default::default()
            };
            let gate = Gate(board.target.clone());
            assert_eq!(
                material_delivery::deliver(&mut board, &collected(&parts()), restore, gate),
                Err(material_delivery::Interrupted {
                    dispatched: 1,
                    uncertain: false,
                    unsent: 2
                })
            );
            assert_eq!(board.sent, ["speech before"]);
            assert_eq!(board.value, if race { "external" } else { "original" });
            assert!(board.failed_clear.is_none());
        }
    }
}
