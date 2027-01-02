use super::*;
use openless_sync_contract::SyncSettings;

fn enable(lab: &Lab) {
    lab.official.store(true, SeqCst);
    lab.usable_device.store(true, SeqCst);
    lab.sync.lock().unwrap().1 = SyncSettings::Accepted(Consent(DisclosureProposal {
        revision: Revision(1),
        disclosure: Revision(7),
        config: SyncConfig {
            destination: Destination::Official,
            scopes: [Scope::Core, Scope::History].into(),
        },
    }));
}
async fn advance(lab: &Lab, ms: u64) {
    lab.time.send_modify(|t| *t += ms * 1_000_000);
    for _ in 0..12 {
        tokio::task::yield_now().await;
    }
}
async fn edit(lab: &Lab, app: &App) {
    lab.pending_edits.fetch_add(1, SeqCst);
    app.done(History(HistoryCommand::ClearUsage)).await;
}
async fn ready(lab: &Lab, n: u64) {
    settle(|| lab.syncing.lock().unwrap().len() as u64 == n).await;
    advance(lab, 0).await;
}
#[tokio::test]
async fn startup_change_debounce_and_idle_pull_share_one_writer() {
    let lab = Lab::new();
    enable(&lab);
    let app = lab.client().await;
    ready(&lab, 1).await;
    edit(&lab, &app).await;
    advance(&lab, 800).await;
    edit(&lab, &app).await;
    advance(&lab, 899).await;
    assert_eq!(lab.sync_attempts.load(SeqCst), 1);
    lab.replica_delay.arm();
    advance(&lab, 1).await;
    settle(|| lab.replica_delay.entered.load(SeqCst)).await;
    edit(&lab, &app).await;
    advance(&lab, 60_000).await;
    assert_eq!(lab.sync_attempts.load(SeqCst), 2);
    lab.replica_delay.resume.notify_one();
    ready(&lab, 3).await;
    advance(&lab, 60_000).await;
    ready(&lab, 4).await;
    assert_eq!(lab.sync_attempts.load(SeqCst), 4);
    app.done(Sync(SyncCommand::Disconnect)).await;
    edit(&lab, &app).await;
    advance(&lab, 120_000).await;
    assert_eq!(lab.sync_attempts.load(SeqCst), 4);
}
#[tokio::test]
async fn automatic_sync_retries_transient_failures_but_not_revocation() {
    let lab = Lab::new();
    enable(&lab);
    lab.sync_faults.lock().unwrap().extend([
        SyncError::Offline,
        SyncError::Busy,
        SyncError::Revoked,
    ]);
    let app = lab.client().await;
    for (i, reason) in [SyncError::Offline, SyncError::Busy, SyncError::Revoked]
        .into_iter()
        .enumerate()
    {
        settle(|| lab.sync_attempts.load(SeqCst) == i as u64 + 1).await;
        assert!(
            matches!(app.view(SnapshotRequest::Sync).await,Projection::Sync(SyncState::Paused(error)) if error==reason)
        );
        edit(&lab, &app).await;
        advance(&lab, 29_999).await;
        assert_eq!(lab.sync_attempts.load(SeqCst), i as u64 + 1);
        advance(&lab, 1).await;
    }
    advance(&lab, 180_000).await;
    assert_eq!(lab.sync_attempts.load(SeqCst), 3);
}
#[tokio::test]
async fn disconnected_unbound_locked_or_signed_out_profiles_do_not_poll() {
    for case in 0..6 {
        let lab = Lab::new();
        enable(&lab);
        match case {
            0 => lab.usable_device.store(false, SeqCst),
            1 => lab.sync_locked.store(true, SeqCst),
            2 => lab.official.store(false, SeqCst),
            3 => lab.pending_recovery.store(true, SeqCst),
            4 => lab.enrollment_pending.store(true, SeqCst),
            _ => lab.sync.lock().unwrap().1 = SyncSettings::Disconnected,
        }
        let app = lab.client().await;
        advance(&lab, 0).await;
        let checks = lab.automatic_checks.load(SeqCst);
        edit(&lab, &app).await;
        advance(&lab, 180_000).await;
        assert_eq!(lab.sync_attempts.load(SeqCst), 0, "dormant case {case}");
        assert_eq!(lab.automatic_checks.load(SeqCst), checks);
    }
}
#[tokio::test]
async fn fresh_consent_is_required_before_an_automatic_attempt_and_replacement_interrupts_it() {
    let lab = Lab::new();
    lab.usable_device.store(true, SeqCst);
    lab.official.store(true, SeqCst);
    let app = lab.client().await;
    let propose = || {
        Sync(SyncCommand::Configure {
            destination: DestinationInput::Official,
            scopes: [Scope::Core].into(),
        })
    };
    app.done(propose()).await;
    advance(&lab, 120_000).await;
    assert_eq!(lab.sync_attempts.load(SeqCst), 0);
    let Projection::Sync(SyncState::AwaitingDisclosure(proposal)) =
        app.view(SnapshotRequest::Sync).await
    else {
        panic!()
    };
    lab.replica_delay.arm();
    app.done(Sync(SyncCommand::AcceptDisclosure {
        proposal: proposal.revision,
    }))
    .await;
    settle(|| lab.replica_delay.entered.load(SeqCst)).await;
    app.done(propose()).await;
    lab.replica_delay.resume.notify_one();
    advance(&lab, 120_000).await;
    assert!(lab.syncing.lock().unwrap().is_empty());
    assert!(matches!(
        app.view(SnapshotRequest::Sync).await,
        Projection::Sync(SyncState::AwaitingDisclosure(_))
    ));
}
async fn begin(app: &App) -> SyncFlowId {
    let OperationOutput::SyncSignIn(SyncSignInStatus::Verification(v)) = app
        .run(Sync(SyncCommand::SignIn(SyncSignIn::Begin)))
        .await
        .unwrap()
    else {
        panic!()
    };
    v.flow
}
fn dav() -> Command {
    Sync(SyncCommand::TestWebDav {
        endpoint: "https://synthetic.invalid".into(),
        username: None,
        secret: input("synthetic"),
    })
}
#[tokio::test]
async fn competing_setup_flows_cannot_reactivate_old_authority() {
    let lab = Lab::new();
    let app = lab.client().await;
    let id = begin(&app).await;
    let OperationOutput::WebDavTested(test) = app.run(dav()).await.unwrap() else {
        panic!()
    };
    assert!(
        app.run(Sync(SyncCommand::SignIn(SyncSignIn::Poll(id))))
            .await
            .is_err()
    );
    let fresh = begin(&app).await;
    assert!(
        app.run(Sync(SyncCommand::ConnectWebDav {
            test,
            scopes: [Scope::Core].into()
        }))
        .await
        .is_err()
    );
    assert!(lab.secrets.lock().unwrap().is_empty());
    lab.auth_delay.arm();
    let delayed = app
        .accept(Sync(SyncCommand::SignIn(SyncSignIn::Poll(fresh))))
        .await
        .unwrap();
    settle(|| lab.auth_delay.entered.load(SeqCst)).await;
    app.run(dav()).await.unwrap();
    assert!(matches!(
        delayed.result.await,
        Err(OperationError::Cancelled)
    ));
    assert!(!lab.official.load(SeqCst));
    let current = begin(&app).await;
    lab.sync_confirm.arm();
    let operation = app
        .accept(Sync(SyncCommand::SignIn(SyncSignIn::Poll(current))))
        .await
        .unwrap();
    settle(|| lab.sync_confirm.entered.load(SeqCst)).await;
    let sign_out = app
        .accept(Sync(SyncCommand::SignIn(SyncSignIn::SignOut)))
        .await
        .unwrap();
    lab.sync_confirm.resume.notify_one();
    assert!(matches!(
        operation.result.await,
        Ok(OperationOutput::SyncSignIn(SyncSignInStatus::Authorized(_)))
    ));
    sign_out.result.await.unwrap();
    assert!(!lab.official.load(SeqCst));
}

#[tokio::test]
async fn unobserved_consent_replacement_cannot_authorize_transfer_to_a_different_service() {
    let lab = Lab::new();
    enable(&lab);
    let app = lab.client().await;
    ready(&lab, 1).await;
    {
        let mut saved = lab.sync.lock().unwrap();
        saved.0.0 += 1;
        let SyncSettings::Accepted(Consent(v)) = &mut saved.1 else {
            panic!()
        };
        v.revision.0 += 1;
        v.config.destination = Destination::WebDav {
            endpoint: "https://changed.invalid".into(),
            account: credentials::CredentialRef("new".into()),
        };
    }
    advance(&lab, 60_000).await;
    assert_eq!(lab.sync_attempts.load(SeqCst), 1);
    assert!(matches!(
        app.view(SnapshotRequest::Sync).await,
        Projection::Sync(SyncState::Paused(SyncError::ConsentRequired))
    ));
    advance(&lab, 120_000).await;
    assert_eq!(lab.sync_attempts.load(SeqCst), 1);
}
#[tokio::test]
async fn cancelling_a_poll_job_also_retires_its_transient_authorization() {
    let lab = Lab::new();
    let app = lab.client().await;
    let id = begin(&app).await;
    lab.auth_delay.arm();
    let poll = || Sync(SyncCommand::SignIn(SyncSignIn::Poll(id)));
    let delayed = app.accept(poll()).await.unwrap();
    settle(|| lab.auth_delay.entered.load(SeqCst)).await;
    app.done(Cancel(delayed.id)).await;
    assert!(matches!(
        delayed.result.await,
        Err(OperationError::Cancelled)
    ));
    lab.auth_delay.resume.notify_one();
    assert!(app.run(poll()).await.is_err());
    assert!(lab.sync_flow.lock().unwrap().is_none());
    assert!(!lab.official.load(SeqCst));
}
