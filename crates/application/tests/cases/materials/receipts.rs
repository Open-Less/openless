use super::*;
use openless_dictation_contract::{
    ForegroundContext, ForegroundScene, HostDocument, SelectionSnapshot, TextDelivery,
};
use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, Mutex, atomic::AtomicBool},
};

struct Field {
    text: String,
    selected: Range<usize>,
    app: String,
    receipt: TargetReceipt,
    edit: Option<EditReceipt>,
    outcomes: HashMap<OperationId, DeliveryOutcome>,
}
impl Field {
    fn invalidate(&mut self) {
        self.receipt.0 += 1;
        self.edit = None;
    }
}

pub(super) struct Editor {
    lab: Arc<Lab>,
    field: Mutex<Field>,
    can_continue: AtomicBool,
    delay: Stall,
}
impl Editor {
    pub(super) fn contents(&self) -> String {
        self.field.lock().unwrap().text.clone()
    }
    fn move_to(&self, app: &str, range: Range<usize>) {
        let mut field = self.field.lock().unwrap();
        field.invalidate();
        field.app = app.into();
        field.selected = range;
    }
}
impl HostDocument for Editor {
    fn selection(&self) -> BoxFuture<'_, Result<SelectionSnapshot, HostError>> {
        Box::pin(async move {
            let field = self.field.lock().unwrap();
            Ok(SelectionSnapshot {
                target: field.receipt,
                text: field.text[field.selected.clone()].into(),
            })
        })
    }
    fn observe(&self, edit: EditReceipt) -> BoxStream<'static, Result<EditObservation, HostError>> {
        self.lab.observe(edit)
    }
}
impl ForegroundContext for Editor {
    fn scene(&self, target: TargetReceipt) -> BoxFuture<'_, Result<ForegroundScene, HostError>> {
        Box::pin(async move {
            let field = self.field.lock().unwrap();
            if field.receipt != target {
                return Err(HostError::StaleReceipt);
            }
            Ok(ForegroundScene {
                application: field.app.clone(),
                browser_domain: None,
                terminal: false,
            })
        })
    }
}
impl TextDelivery for Editor {
    fn supports_continuation(&self) -> bool {
        self.can_continue.load(SeqCst)
    }
    fn continuation(&self, edit: EditReceipt) -> BoxFuture<'_, Result<TargetReceipt, HostError>> {
        Box::pin(async move {
            self.delay.wait().await;
            let field = self.field.lock().unwrap();
            if !self.supports_continuation()
                || field.edit != Some(edit)
                || !field.selected.is_empty()
            {
                return Err(HostError::StaleReceipt);
            }
            Ok(field.receipt)
        })
    }
    fn apply(
        &self,
        operation: OperationId,
        target: TargetReceipt,
        text: String,
    ) -> BoxFuture<'_, Result<DeliveryOutcome, HostError>> {
        Box::pin(async move {
            let mut field = self.field.lock().unwrap();
            if let Some(outcome) = field.outcomes.get(&operation) {
                return Ok(*outcome);
            }
            if field.receipt != target {
                return Ok(DeliveryOutcome::TargetChanged);
            }
            let requested = *self.lab.outcome.lock().unwrap();
            field.invalidate();
            if matches!(
                requested,
                DeliveryOutcome::Applied(_) | DeliveryOutcome::OutcomeUnknown
            ) {
                let range = field.selected.clone();
                let caret = range.start + text.len();
                field.text.replace_range(range, &text);
                field.selected = caret..caret;
                self.lab.delivered.lock().unwrap().push(text);
            }
            let outcome = if matches!(requested, DeliveryOutcome::Applied(_)) {
                let edit = EditReceipt(1024 + field.receipt.0);
                field.edit = Some(edit);
                DeliveryOutcome::Applied(edit)
            } else {
                requested
            };
            field.outcomes.insert(operation, outcome);
            Ok(outcome)
        })
    }
    fn restore(
        &self,
        _: OperationId,
        _: EditReceipt,
    ) -> BoxFuture<'_, Result<DeliveryOutcome, HostError>> {
        Box::pin(async { Err(HostError::Unsupported) })
    }
}

pub(super) async fn hosted(lab: &Arc<Lab>) -> (App, Arc<Editor>) {
    let editor = Arc::new(Editor {
        lab: lab.clone(),
        field: Mutex::new(Field {
            text: "head Original tail".into(),
            selected: 5..13,
            app: "editor".into(),
            receipt: TargetReceipt(10),
            edit: None,
            outcomes: HashMap::new(),
        }),
        can_continue: true.into(),
        delay: Stall::default(),
    });
    let mut ports = lab.ports();
    ports.dictation.document = editor.clone();
    ports.dictation.delivery = editor.clone();
    ports.dictation.foreground = editor.clone();
    let app = App(lab
        .launch_with_ports(CliIntent::ShowMain, ports)
        .await
        .unwrap()
        .unwrap());
    (app, editor)
}

async fn start_queue() -> (Arc<Lab>, App, Arc<Editor>, AcceptedOperation) {
    let lab = Lab::new();
    {
        let mut prefs = lab.settings.lock().unwrap();
        prefs.settings.capture.polish_skip_chars = 200;
        prefs.settings.capture.insertion.at_cursor = true;
    }
    let (app, editor) = hosted(&lab).await;
    let (_, first) = held_first(&app, &lab).await;
    (lab, app, editor, first)
}
async fn stop(lab: &Lab, app: &App, id: SessionId, answer: &str) -> AcceptedOperation {
    lab.answers.lock().unwrap().push_back(Ok(answer.to_owned()));
    let count = lab.requests.lock().unwrap().len();
    lab.capture.send(Ok(frame(0))).await;
    let op = app
        .accept(Dictation(DictationCommand::Stop(id)))
        .await
        .unwrap();
    settle(|| lab.requests.lock().unwrap().len() > count).await;
    op
}
async fn history_rows(app: &App) -> Vec<DictationRecord> {
    let Projection::Records(rows) = app
        .view(SnapshotRequest::Records(HistoryQuery {
            source: None,
            text: None,
            channel: None,
            time: None,
            page: page(),
        }))
        .await
    else {
        panic!()
    };
    rows.items
}

#[tokio::test]
async fn three_shared_targets_follow_attested_edits_even_if_the_middle_is_cancelled() {
    for cancel in [false, true] {
        let (lab, app, editor, first) = start_queue().await;
        let id = app.start().await;
        let middle = stop(&lab, &app, id, "Second").await;
        let last = stop(&lab, &app, app.start().await, "Third").await;
        if cancel {
            app.done(Dictation(DictationCommand::Cancel(id))).await;
        }
        finish_first(&lab).await;
        first.result.await.unwrap();
        let second = middle.result.await;
        if cancel {
            assert!(matches!(second, Err(OperationError::Cancelled)))
        } else {
            second.unwrap();
        }
        last.result.await.unwrap();
        assert_eq!(
            editor.contents(),
            if cancel {
                "head FirstThird tail"
            } else {
                "head FirstSecondThird tail"
            }
        );
        assert!(lab.clipboard.lock().unwrap().is_empty());
        let mut rows = history_rows(&app).await;
        rows.reverse();
        let expected = if cancel {
            vec!["First", "Third"]
        } else {
            vec!["First", "Second", "Third"]
        };
        assert_eq!(
            rows.iter()
                .map(|r| r.final_text.as_str())
                .collect::<Vec<_>>(),
            expected
        );
        assert!(
            rows.iter()
                .all(|r| r.delivery == Some(DeliveryStatus::Inserted))
        );
    }
}

#[tokio::test]
async fn equal_contents_at_a_new_target_or_absent_proof_cannot_authorize_a_write() {
    for case in [
        "unsupported",
        "same-caret-new-receipt",
        "other-application",
        "revoked",
    ] {
        let (lab, app, editor, first) = start_queue().await;
        let next = app.start().await;
        if case == "unsupported" {
            editor.can_continue.store(false, SeqCst);
        }
        finish_first(&lab).await;
        first.result.await.unwrap();
        match case {
            "unsupported" => {}
            "same-caret-new-receipt" => editor.move_to("editor", 10..10),
            "other-application" => editor.move_to("mail", 10..10),
            _ => {
                lab.document.store(false, SeqCst);
                app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
                    .await;
                lab.document.store(true, SeqCst);
                app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
                    .await;
            }
        }
        stop(&lab, &app, next, "Second").await.result.await.unwrap();
        assert_eq!(editor.contents(), "head First tail");
        assert_eq!(&*lab.clipboard.lock().unwrap(), &["Second"]);
        let rows = history_rows(&app).await;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].delivery, Some(DeliveryStatus::Copied));
    }
}

#[tokio::test]
async fn successor_proof_does_not_retain_the_original_selected_text_for_polishing() {
    let lab = Lab::new();
    let (app, editor) = hosted(&lab).await;
    let (_, first) = held_first(&app, &lab).await;
    let next = app.start().await;
    lab.answers
        .lock()
        .unwrap()
        .push_back(Ok("First draft".into()));
    finish_first(&lab).await;
    first.result.await.unwrap();
    assert_eq!(editor.contents(), "head First draft tail");
    assert!(lab.capture.active());
    lab.answers
        .lock()
        .unwrap()
        .extend(["second", "Second draft"].map(|v| Ok(v.into())));
    lab.capture.send(Ok(frame(0))).await;
    app.done(Dictation(DictationCommand::Stop(next))).await;
    assert_eq!(editor.contents(), "head First draftSecond draft tail");
    let requests = lab.requests.lock().unwrap();
    assert!(requests[1].1.join(" ").contains("Original"));
    assert!(!requests[3].1.join(" ").contains("Original"));
}

#[tokio::test]
async fn delayed_attestation_cannot_cross_focus_loss_or_document_regrant() {
    for revoked in [false, true] {
        let (lab, app, editor, first) = start_queue().await;
        let second = app.start().await;
        editor.delay.arm();
        finish_first(&lab).await;
        settle(|| editor.delay.entered.load(SeqCst)).await;
        if revoked {
            lab.document.store(false, SeqCst);
            app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
                .await;
            lab.document.store(true, SeqCst);
            app.done(Lifecycle(LifecycleCommand::RecheckPermissions))
                .await;
        } else {
            editor.move_to("editor", 10..10);
        }
        editor.delay.resume.notify_one();
        first.result.await.unwrap();
        stop(&lab, &app, second, "Second")
            .await
            .result
            .await
            .unwrap();
        assert_eq!(editor.contents(), "head First tail");
        assert_eq!(&*lab.clipboard.lock().unwrap(), &["Second"]);
    }
}

#[tokio::test]
async fn a_new_field_uses_only_its_own_receipt_even_when_the_text_is_identical() {
    let (lab, app, editor, first) = start_queue().await;
    editor.move_to("mail", 5..13);
    let id = app.start().await;
    finish_first(&lab).await;
    first.result.await.unwrap();
    stop(&lab, &app, id, "Second").await.result.await.unwrap();
    assert_eq!(editor.contents(), "head Second tail");
    assert_eq!(&*lab.clipboard.lock().unwrap(), &["First"]);
    assert_eq!(
        history_rows(&app).await[0].application.as_deref(),
        Some("mail")
    );
}

#[tokio::test]
async fn an_uncertain_edit_cannot_move_a_queue_even_if_the_editor_did_insert() {
    let (lab, app, editor, first) = start_queue().await;
    let second = stop(&lab, &app, app.start().await, "Second").await;
    *lab.outcome.lock().unwrap() = DeliveryOutcome::OutcomeUnknown;
    finish_first(&lab).await;
    for op in [first, second] {
        assert!(matches!(
            op.result.await,
            Err(OperationError::DeliveryUnknown)
        ));
    }
    assert_eq!(editor.contents(), "head First tail");
    assert!(lab.clipboard.lock().unwrap().is_empty());
    let rows = history_rows(&app).await;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].final_text, "Second");
    assert_eq!(rows[0].delivery, Some(DeliveryStatus::Failed));
    assert_eq!(rows[1].delivery, Some(DeliveryStatus::Unknown));
}

#[tokio::test]
async fn retiring_an_applied_prefix_preserves_both_transcripts_without_another_effect() {
    let lab = Lab::new();
    lab.settings
        .lock()
        .unwrap()
        .settings
        .capture
        .segment_seconds = Some(1);
    lab.block_after.store(2, SeqCst);
    lab.answers
        .lock()
        .unwrap()
        .extend(["one", "First"].map(|s| Ok(s.into())));
    let (app, editor) = hosted(&lab).await;
    let id = app.start().await;
    let mut audio = frame(0);
    audio.samples = audio.samples.repeat(12);
    lab.capture.send(Ok(audio)).await;
    let first = app
        .accept(Dictation(DictationCommand::Stop(id)))
        .await
        .unwrap();
    settle(|| lab.blocked.active() && editor.contents() == "head First tail").await;
    let next = app.start().await;
    app.done(Dictation(DictationCommand::Cancel(id))).await;
    lab.block_after.store(u64::MAX, SeqCst);
    lab.answers.lock().unwrap().push_back(Ok("suffix".into()));
    finish_first(&lab).await;
    assert!(matches!(first.result.await, Err(OperationError::Cancelled)));
    lab.answers
        .lock()
        .unwrap()
        .extend(["two", "Second"].map(|s| Ok(s.into())));
    lab.capture.send(Ok(frame(0))).await;
    let outcome = app.run(Dictation(DictationCommand::Stop(next))).await;
    assert_eq!(editor.contents(), "head First tail");
    assert!(matches!(outcome, Err(OperationError::Cancelled)));
    assert!(lab.clipboard.lock().unwrap().is_empty());
    let rows = history_rows(&app).await;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].final_text, "Second");
    assert_eq!(rows[1].final_text, "First suffix");
}

#[tokio::test]
async fn quitting_abandons_a_delayed_handoff_without_losing_the_confirmed_edit() {
    let (lab, app, editor, first) = start_queue().await;
    app.start().await;
    editor.delay.arm();
    finish_first(&lab).await;
    settle(|| editor.delay.entered.load(SeqCst)).await;
    app.done(Lifecycle(LifecycleCommand::Dispatch(CliIntent::Quit)))
        .await;
    first.result.await.unwrap();
    assert_eq!(editor.contents(), "head First tail");
    assert!(lab.clipboard.lock().unwrap().is_empty());
    assert_eq!(lab.records.lock().unwrap().len(), 1);
    assert_eq!(
        lab.records.lock().unwrap()[0].delivery,
        Some(DeliveryStatus::Inserted)
    );
}

#[tokio::test]
async fn cancelling_the_waiting_stop_during_attestation_cannot_replay_its_text() {
    let (lab, app, editor, first) = start_queue().await;
    let second = stop(&lab, &app, app.start().await, "Second").await;
    editor.delay.arm();
    finish_first(&lab).await;
    settle(|| editor.delay.entered.load(SeqCst)).await;
    app.done(Cancel(second.id)).await;
    editor.delay.resume.notify_one();
    first.result.await.unwrap();
    assert!(matches!(
        second.result.await,
        Err(OperationError::Cancelled)
    ));
    assert_eq!(editor.contents(), "head First tail");
    assert!(lab.clipboard.lock().unwrap().is_empty());
    assert_eq!(history_rows(&app).await.len(), 1);
}
