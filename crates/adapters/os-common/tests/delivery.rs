use futures::{executor::block_on, future::poll_fn};
use openless_dictation_contract::*;
use openless_os_common::{Document, Editor, Mutation};
use openless_values::OperationId;
use std::sync::{Arc, Mutex};

#[derive(Clone, PartialEq)]
struct Field {
    app: u32,
    text: String,
    caret: usize,
}
#[derive(Clone)]
struct Fake(Arc<Mutex<(Field, u32, bool)>>);
impl Editor for Fake {
    type Focus = Field;
    fn capture(&self) -> Result<(Field, String), HostError> {
        let current = self.0.lock().unwrap().0.clone();
        Ok((current.clone(), current.text))
    }
    fn context(&self, target: &Field) -> Result<ForegroundScene, HostError> {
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
        state.1 += 1;
        state.0.text = text.to_owned();
        if state.2 {
            return Ok(Mutation::Uncertain);
        }
        Ok(Mutation::Confirmed(state.0.clone()))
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
        false,
    ))));
    let host = Document::new(fake.clone());
    block_on(async {
        let old = host.selection().await.unwrap();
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
        fake.0.lock().unwrap().2 = true;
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
