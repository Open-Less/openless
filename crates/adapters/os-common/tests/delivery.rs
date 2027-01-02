use futures::{executor::block_on, future::poll_fn};
use openless_dictation_contract::*;
use openless_os_common::{Document, Editor, Mutation};
use openless_values::{OperationId, SessionId};
use std::sync::{Arc, Mutex};

#[derive(Clone, PartialEq)]
struct Field {
    app: u32,
    text: String,
    caret: usize,
}
#[derive(Clone)]
struct Fake(Arc<Mutex<(Field, u32, Dispatch)>>);
#[derive(Clone, Copy, PartialEq)]
enum Dispatch {
    Confirm,
    Refuse,
    Unknown,
}
impl Editor for Fake {
    type Focus = Field;
    const CAN_CONTINUE: bool = true;
    fn target_access(&self, focus: &Self::Focus) -> Result<Option<TargetAccess>, HostError> {
        let app = focus.app;
        let state = self.0.clone();
        Ok(Some(Box::new(move || state.lock().unwrap().0.app == app)))
    }
    fn continuation(&self, target: &Field) -> Result<Field, HostError> {
        self.context(target)?;
        Ok(target.clone())
    }
    fn capture(&self) -> Result<(Field, String), HostError> {
        let current = self.0.lock().unwrap().0.clone();
        Ok((current.clone(), current.text))
    }
    fn context(&self, target: &Field) -> Result<ForegroundScene, HostError> {
        if self.0.lock().unwrap().0 != *target {
            return Err(HostError::StaleReceipt);
        }
        Ok(ForegroundScene {
            application: target.app.to_string(),
            browser_domain: None,
            terminal: false,
        })
    }
    fn replace(&self, target: &Field, text: &str) -> Result<Mutation<Field>, HostError> {
        let mut state = self.0.lock().unwrap();
        if state.0 != *target {
            return Ok(Mutation::Changed);
        }
        if state.2 == Dispatch::Refuse {
            return Ok(Mutation::Rejected);
        }
        state.1 += 1;
        state.0.text = text.to_owned();
        if state.2 == Dispatch::Unknown {
            return Ok(Mutation::Uncertain);
        }
        Ok(Mutation::Confirmed(state.0.clone()))
    }
    fn replace_materials(
        &self,
        target: &Field,
        session: SessionId,
        parts: &[DeliveryPart],
    ) -> Result<Mutation<Field>, HostError> {
        let mut output = String::new();
        for part in parts {
            match part {
                DeliveryPart::Text(text) => output.push_str(text),
                DeliveryPart::Material(id) if session == SessionId(101) && id.0 == 7 => {
                    output.push('🖼')
                }
                DeliveryPart::Material(_) => return Ok(Mutation::Rejected),
            }
        }
        self.replace(target, &output)
    }
    fn observed(&self, target: &Field) -> Result<String, HostError> {
        let current = &self.0.lock().unwrap().0;
        if target.app != current.app {
            return Err(HostError::StaleReceipt);
        }
        Ok(current.text.clone())
    }
}

#[test]
fn caret_and_app_drift_abort_replay_is_idempotent_and_undo_needs_exact_edit() {
    let fake = Fake(Arc::new(Mutex::new((
        Field {
            app: 1,
            text: "旧🙂".into(),
            caret: 0,
        },
        0,
        Dispatch::Confirm,
    ))));
    let host = Document::new(fake.clone());
    block_on(async {
        let old = host.selection().await.unwrap();
        let access = host.target_access(old.target).unwrap().unwrap();
        assert!(access());
        assert_eq!(host.selection().await.unwrap().target, old.target);
        fake.0.lock().unwrap().0.caret = 3;
        assert_eq!(
            host.apply(OperationId(1), old.target, "lost".into()).await,
            Ok(DeliveryOutcome::TargetChanged)
        );
        let target = host.selection().await.unwrap().target;
        let applied = host
            .apply(OperationId(2), target, "新".into())
            .await
            .unwrap();
        let DeliveryOutcome::Applied(edit) = applied else {
            panic!("no edit")
        };
        assert_eq!(
            host.apply(OperationId(2), target, "新".into()).await,
            Ok(applied)
        );
        assert_eq!(fake.0.lock().unwrap().1, 1);
        let successor = host.continuation(edit).await.unwrap();
        assert_ne!(successor, target);
        assert_eq!(host.selection().await.unwrap().target, successor);
        assert!(matches!(
            host.restore(OperationId(3), edit).await,
            Ok(DeliveryOutcome::Applied(_))
        ));
        assert_eq!(fake.0.lock().unwrap().0.text, "旧🙂");
        let target = host.selection().await.unwrap().target;
        let DeliveryOutcome::Applied(changed) = host
            .apply(OperationId(4), target, "again".into())
            .await
            .unwrap()
        else {
            panic!()
        };
        let mut observation = host.observe(changed);
        fake.0.lock().unwrap().0.text = "user edit".into();
        assert_eq!(
            host.continuation(changed).await,
            Err(HostError::StaleReceipt)
        );
        let observed = poll_fn(|cx| observation.as_mut().poll_next(cx))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(observed.current_text, "user edit");
        assert_eq!(
            host.restore(OperationId(5), changed).await,
            Ok(DeliveryOutcome::TargetChanged)
        );
        fake.0.lock().unwrap().0.app = 2;
        assert!(!access());
        assert!(matches!(
            host.target_access(old.target),
            Err(HostError::StaleReceipt)
        ));
        let other = host.selection().await.unwrap().target;
        assert!(host.target_access(other).unwrap().unwrap()());
        assert!(
            poll_fn(|cx| observation.as_mut().poll_next(cx))
                .await
                .is_none()
        );
        assert!(matches!(
            host.scene(target).await,
            Err(HostError::StaleReceipt)
        ));
        assert_eq!(fake.0.lock().unwrap().1, 3);
        let target = host.selection().await.unwrap().target;
        fake.0.lock().unwrap().2 = Dispatch::Unknown;
        for _ in 0..2 {
            assert_eq!(
                host.apply(OperationId(6), target, "unconfirmed".into())
                    .await,
                Ok(DeliveryOutcome::OutcomeUnknown)
            );
        }
        assert_eq!(fake.0.lock().unwrap().1, 4);
    });
}

struct Copies(Mutex<Vec<String>>, bool);
impl Clipboard for Copies {
    fn copy(&self, text: String) -> openless_values::BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async move {
            if self.1 {
                return Err(HostError::Unavailable);
            }
            self.0.lock().unwrap().push(text);
            Ok(())
        })
    }
}

#[test]
fn engine_binds_a_document_once_and_only_mutates_the_captured_editor() {
    use openless_domain_dictation::{Destination, Engine, Flush, Reason, Settings};
    use openless_providers_contract::{TextStatus, TextUpdate};
    use openless_values::{AudioFrame, MonotonicTick, SequenceNo};
    block_on(async {
        for (dispatch, drifted, copy_denied) in [
            (Dispatch::Confirm, false, false),
            (Dispatch::Confirm, true, false),
            (Dispatch::Refuse, false, false),
            (Dispatch::Refuse, false, true),
            (Dispatch::Unknown, false, false),
        ] {
            let fake = Fake(Arc::new(Mutex::new((
                Field {
                    app: 7,
                    text: "identical".into(),
                    caret: 0,
                },
                0,
                dispatch,
            ))));
            let host = Document::new(fake.clone());
            let copies = Copies(Mutex::default(), copy_denied);
            let destination = Destination {
                document: &host,
                context: &host,
                delivery: &host,
                clipboard: &copies,
            };
            let mut engine = Engine::new(Settings::default()).unwrap();
            engine
                .command(DictationCommand::Start {
                    activation: Activation::Manual,
                    target: DictationTarget {
                        style: StyleTarget::Automatic,
                        translate_to: None,
                    },
                })
                .unwrap();
            let session = engine.input_session().unwrap();
            engine.bind(session, &destination).await.unwrap();
            engine
                .audio(
                    session,
                    AudioFrame {
                        sequence: SequenceNo(0),
                        timestamp: MonotonicTick(0),
                        sample_rate: 16000.try_into().unwrap(),
                        channels: 1.try_into().unwrap(),
                        samples: vec![0.3; 1600],
                        discontinuity: false,
                    },
                )
                .unwrap();
            engine.command(DictationCommand::Stop(session)).unwrap();
            let request = engine.next_request(|_| None).unwrap().unwrap();
            engine
                .update(
                    session,
                    request.sequence,
                    TextUpdate {
                        segment: 0,
                        text: "spoken".into(),
                        status: TextStatus::Final,
                    },
                )
                .unwrap();
            engine.complete(session, request.sequence, Ok(())).unwrap();
            assert!(engine.next_request(|_| None).unwrap().is_none());
            if drifted {
                fake.0.lock().unwrap().0.app = 8;
            }
            let result = engine
                .flush(session, OperationId(44), &destination)
                .await
                .unwrap();
            let editor = fake.0.lock().unwrap();
            if copy_denied {
                assert_eq!(
                    result,
                    Flush::CopyFailed(Reason::Refused, HostError::Unavailable)
                );
                assert_eq!(editor.1, 0);
                assert_eq!(engine.remaining(), "spoken");
            } else if dispatch == Dispatch::Unknown {
                assert_eq!(result, Flush::Uncertain);
                assert_eq!(editor.1, 1);
                assert_eq!(engine.remaining(), "spoken");
                assert!(copies.0.lock().unwrap().is_empty());
            } else if drifted || dispatch == Dispatch::Refuse {
                let reason = if drifted {
                    Reason::TargetChanged
                } else {
                    Reason::Refused
                };
                assert_eq!(result, Flush::Copied(reason));
                assert_eq!(editor.1, 0);
                assert_eq!(editor.0.text, "identical");
                assert_eq!(*copies.0.lock().unwrap(), ["spoken"]);
            } else {
                assert!(matches!(result, Flush::Finished(_)));
                assert_eq!(editor.1, 1);
                assert_eq!(editor.0.text, "spoken");
                assert!(copies.0.lock().unwrap().is_empty());
            }
        }
    });
}

#[test]
fn mixed_delivery_rechecks_the_owner_and_caret_and_never_retries_after_unknown() {
    block_on(async {
        let editor = Fake(Arc::new(Mutex::new((
            Field {
                app: 6,
                text: "draft".into(),
                caret: 5,
            },
            0,
            Dispatch::Confirm,
        ))));
        let document = Document::new(editor.clone());
        let parts = || {
            vec![
                DeliveryPart::Text("新".into()),
                DeliveryPart::Material(MaterialId(7)),
                DeliveryPart::Text("图".into()),
            ]
        };
        let target = document.selection().await.unwrap().target;
        assert_eq!(
            document
                .apply_materials(OperationId(12), target, SessionId(102), parts())
                .await,
            Ok(DeliveryOutcome::DefinitelyUnapplied)
        );
        let target = document.selection().await.unwrap().target;
        editor.0.lock().unwrap().0.caret = 1;
        assert_eq!(
            document
                .apply_materials(OperationId(13), target, SessionId(101), parts())
                .await,
            Ok(DeliveryOutcome::TargetChanged)
        );
        assert_eq!(editor.0.lock().unwrap().1, 0);
        let target = document.selection().await.unwrap().target;
        editor.0.lock().unwrap().2 = Dispatch::Unknown;
        for _ in 0..2 {
            assert_eq!(
                document
                    .apply_materials(OperationId(14), target, SessionId(101), parts())
                    .await,
                Ok(DeliveryOutcome::OutcomeUnknown)
            );
        }
        assert_eq!(
            document
                .apply(OperationId(14), target, "duplicate".into())
                .await,
            Ok(DeliveryOutcome::OutcomeUnknown)
        );
        let current = editor.0.lock().unwrap();
        assert_eq!((current.0.text.as_str(), current.1), ("新🖼图", 1));
    })
}
