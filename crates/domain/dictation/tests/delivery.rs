mod common;
use common::*;
use std::{
    future::{Future, ready},
    sync::Mutex,
    task::{Context, Poll, Waker},
};

struct Host {
    target: Mutex<TargetReceipt>,
    terminal: bool,
    outcome: Result<DeliveryOutcome, HostError>,
    copies: Mutex<Vec<String>>,
    edits: Mutex<Vec<(OperationId, TargetReceipt, String)>>,
    reject_copy: bool,
}

impl Host {
    fn editor() -> Self {
        Self {
            target: Mutex::new(TargetReceipt(1)),
            terminal: false,
            outcome: Ok(DeliveryOutcome::Applied(EditReceipt(44))),
            copies: Mutex::default(),
            edits: Mutex::default(),
            reject_copy: false,
        }
    }
    fn ports(&self) -> Destination<'_> {
        Destination {
            document: self,
            context: self,
            delivery: self,
            clipboard: self,
        }
    }
}

impl HostDocument for Host {
    fn selection(&self) -> BoxFuture<'_, Result<SelectionSnapshot, HostError>> {
        Box::pin(ready(Ok(SelectionSnapshot {
            target: *self.target.lock().unwrap(),
            text: String::new(),
        })))
    }
    fn observe(&self, _: EditReceipt) -> BoxStream<'static, Result<EditObservation, HostError>> {
        panic!("unexpected observation")
    }
}
impl ForegroundContext for Host {
    fn scene(&self, _: TargetReceipt) -> BoxFuture<'_, Result<ForegroundScene, HostError>> {
        Box::pin(ready(Ok(ForegroundScene {
            application: "Editor".into(),
            browser_domain: None,
            terminal: self.terminal,
        })))
    }
}
impl TextDelivery for Host {
    fn apply(
        &self,
        op: OperationId,
        t: TargetReceipt,
        text: String,
    ) -> BoxFuture<'_, Result<DeliveryOutcome, HostError>> {
        self.edits.lock().unwrap().push((op, t, text));
        Box::pin(ready(self.outcome))
    }
    fn restore(
        &self,
        _: OperationId,
        _: EditReceipt,
    ) -> BoxFuture<'_, Result<DeliveryOutcome, HostError>> {
        panic!("unexpected restore")
    }
}
impl Clipboard for Host {
    fn copy(&self, text: String) -> BoxFuture<'_, Result<(), HostError>> {
        self.copies.lock().unwrap().push(text);
        Box::pin(ready(if self.reject_copy {
            Err(HostError::Unavailable)
        } else {
            Ok(())
        }))
    }
}
fn run<F: Future>(f: F) -> F::Output {
    let Poll::Ready(result) = std::pin::pin!(f).poll(&mut Context::from_waker(Waker::noop()))
    else {
        panic!("fake stalled")
    };
    result
}

fn prepare(h: &Host, seconds: usize, text: &str) -> Engine {
    let mut e = start(Settings {
        segment_seconds: Some(1),
        ..Settings::default()
    });
    run(e.bind(ID, &h.ports())).unwrap();
    e.audio(ID, frame(0, vec![0.1; 16000 * seconds])).unwrap();
    e.command(DictationCommand::Stop(ID)).unwrap();
    let job = next(&mut e);
    reply(&mut e, &job, text);
    assert!(e.next_request(|_| None).unwrap().is_none());
    e
}

#[test]
fn drift_rejected_before_edit_and_definite_failures_copy_once_but_unknown_never_retries() {
    for (drift, result, expected) in [
        (
            true,
            Ok(DeliveryOutcome::Applied(EditReceipt(44))),
            Flush::Copied(Reason::TargetChanged),
        ),
        (
            false,
            Err(HostError::PermissionDenied),
            Flush::Copied(Reason::Host(HostError::PermissionDenied)),
        ),
        (
            false,
            Ok(DeliveryOutcome::DefinitelyUnapplied),
            Flush::Copied(Reason::Refused),
        ),
        (
            false,
            Ok(DeliveryOutcome::TargetChanged),
            Flush::Copied(Reason::TargetChanged),
        ),
        (false, Ok(DeliveryOutcome::OutcomeUnknown), Flush::Uncertain),
        (
            false,
            Ok(DeliveryOutcome::Applied(EditReceipt(44))),
            Flush::Finished(EditReceipt(44)),
        ),
    ] {
        let h = Host {
            outcome: result,
            ..Host::editor()
        };
        let mut e = prepare(&h, 1, "important");
        if drift {
            *h.target.lock().unwrap() = TargetReceipt(2);
        }
        assert_eq!(run(e.flush(ID, OperationId(17), &h.ports())), Ok(expected));
        assert!(run(e.flush(ID, OperationId(18), &h.ports())).is_err());
        assert_eq!(h.edits.lock().unwrap().len(), usize::from(!drift));
        assert_eq!(
            h.copies.lock().unwrap().len(),
            usize::from(matches!(expected, Flush::Copied(_)))
        );
        if expected == Flush::Uncertain {
            assert_eq!(e.remaining(), "important");
        }
    }
}

#[test]
fn failed_clipboard_and_unsafe_terminal_input_retain_recoverable_text() {
    let h = Host {
        terminal: true,
        reject_copy: true,
        ..Host::editor()
    };
    let mut e = prepare(&h, 1, "hello\nworld");
    assert_eq!(
        run(e.flush(ID, OperationId(17), &h.ports())),
        Ok(Flush::CopyFailed(
            Reason::UnsafeTerminal,
            HostError::Unavailable
        ))
    );
    assert!(h.edits.lock().unwrap().is_empty());
    assert_eq!(e.remaining(), "hello\nworld");
}

#[test]
fn a_complete_voice_phrase_in_one_frame_can_bind_once_before_inference() {
    let host = Host::editor();
    let mut engine = Engine::new(Settings {
        silence_ms: Some(40),
        ..Settings::default()
    })
    .unwrap();
    engine
        .command(DictationCommand::SetVoiceActivation(true))
        .unwrap();
    assert!(engine.wake("start", "start").unwrap());
    let mut samples = vec![0.15; 640];
    samples.extend(vec![0.; 800]);
    engine.audio(ID, frame(0, samples)).unwrap();
    assert!(matches!(engine.state(), DictationState::Processing { .. }));
    run(engine.bind(ID, &host.ports())).unwrap();
    assert_eq!(
        run(engine.bind(ID, &host.ports())),
        Err(Error::InvalidTransition)
    );
}

#[test]
fn stream_commits_stable_prefix_once_and_terminal_coalesces_until_final() {
    for terminal in [false, true] {
        let h = Host {
            terminal,
            ..Host::editor()
        };
        let mut e = start(Settings {
            segment_seconds: Some(1),
            ..Settings::default()
        });
        assert!(e.scene().is_none());
        run(e.bind(ID, &h.ports())).unwrap();
        let scene = e.scene().unwrap();
        assert_eq!(
            (scene.application.as_str(), scene.terminal),
            ("Editor", terminal)
        );
        e.audio(ID, frame(0, vec![0.1; 32000])).unwrap();
        e.command(DictationCommand::Stop(ID)).unwrap();
        let first = next(&mut e);
        reply(&mut e, &first, "hello");
        let last = next(&mut e);
        let result = run(e.flush(ID, OperationId(17), &h.ports())).unwrap();
        if terminal {
            assert_eq!(result, Flush::Deferred);
        } else {
            assert_eq!(result, Flush::Inserted(EditReceipt(44)));
            assert_eq!(
                e.continue_at(ID, EditReceipt(90), TargetReceipt(2)),
                Err(Error::InvalidContinuation)
            );
            assert_eq!(
                e.continue_at(ID, EditReceipt(44), TargetReceipt(1)),
                Err(Error::InvalidContinuation)
            );
            *h.target.lock().unwrap() = TargetReceipt(2);
            e.continue_at(ID, EditReceipt(44), TargetReceipt(2))
                .unwrap();
        }
        reply(&mut e, &last, "world");
        assert!(e.next_request(|_| None).unwrap().is_none());
        assert_eq!(
            run(e.flush(ID, OperationId(18), &h.ports())),
            Ok(Flush::Finished(EditReceipt(44)))
        );
        let edits = h.edits.lock().unwrap();
        assert_eq!(edits.len(), if terminal { 1 } else { 2 });
        assert_eq!(
            edits.iter().map(|(_, _, s)| s.as_str()).collect::<String>(),
            "hello world"
        );
        assert!(h.copies.lock().unwrap().is_empty());
    }
}

#[test]
fn dropped_apply_cannot_replay_and_preserves_the_pending_recognition() {
    struct Pending;
    impl TextDelivery for Pending {
        fn apply(
            &self,
            _: OperationId,
            _: TargetReceipt,
            _: String,
        ) -> BoxFuture<'_, Result<DeliveryOutcome, HostError>> {
            Box::pin(std::future::pending())
        }
        fn restore(
            &self,
            _: OperationId,
            _: EditReceipt,
        ) -> BoxFuture<'_, Result<DeliveryOutcome, HostError>> {
            panic!("unexpected restore")
        }
    }
    let h = Host::editor();
    let mut e = start(Settings {
        segment_seconds: Some(1),
        ..Settings::default()
    });
    run(e.bind(ID, &h.ports())).unwrap();
    e.audio(ID, frame(0, vec![0.1; 32000])).unwrap();
    e.command(DictationCommand::Stop(ID)).unwrap();
    let first = next(&mut e);
    reply(&mut e, &first, "recover");
    let last = next(&mut e);
    e.update(
        ID,
        last.sequence,
        TextUpdate {
            segment: 0,
            text: "everything".into(),
            status: TextStatus::Final,
        },
    )
    .unwrap();
    {
        let ports = Destination {
            delivery: &Pending,
            ..h.ports()
        };
        let mut job = std::pin::pin!(e.flush(ID, OperationId(29), &ports));
        assert!(
            job.as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
    }
    assert_eq!(e.end(), Some(End::Undelivered));
    assert!(run(e.flush(ID, OperationId(30), &h.ports())).is_err());
    assert_eq!(e.remaining(), "recover everything");
    assert!(h.edits.lock().unwrap().is_empty() && h.copies.lock().unwrap().is_empty());
}
