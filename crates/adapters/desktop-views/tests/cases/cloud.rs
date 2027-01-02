use super::*;

#[test]
fn consent_binds_to_the_reviewed_proposal_and_disconnect_requires_confirmation() {
    let mut h = Harness::open();
    h.core
        .sync
        .replace(SyncState::AwaitingDisclosure(DisclosureProposal {
            revision: Revision(12),
            disclosure: Revision(3),
            config: SyncConfig {
                destination: Destination::Official,
                scopes: [Scope::Core, Scope::History].into(),
            },
        }));
    h.click("shell.footer.settings");
    h.click("modal.sections.cloudServices");
    h.see("vaultSync.official");
    h.see("vaultSync.history");
    h.click("vaultSync.accept");
    h.expect(|c| {
        matches!(
            c,
            Command::Sync(SyncCommand::AcceptDisclosure {
                proposal: Revision(12)
            })
        )
    });
    h.core.sync.replace(SyncState::Ready {
        recovery_pending: false,
        consent: Consent(DisclosureProposal {
            revision: Revision(12),
            disclosure: Revision(3),
            config: SyncConfig {
                destination: Destination::Official,
                scopes: [Scope::Core, Scope::History].into(),
            },
        }),
        devices: vec![DeviceId(9)],
    });
    h.event(EventPayload::Changed(Feature::Sync));
    h.click("vaultSync.advanced");
    h.click("vaultSync.disconnect");
    h.see("vaultSync.disconnectHint");
    assert!(!h.submitted(|c| matches!(c, Command::Sync(SyncCommand::Disconnect))));
    h.click("common.confirmAction");
    h.expect(|c| matches!(c, Command::Sync(SyncCommand::Disconnect)));
}

#[test]
fn webdav_configuration_keeps_credentials_private_and_leaving_clears_recovery() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.cloudServices");
    h.click("vaultSync.customServer");
    h.edit("vaultSync.url", "https://example.invalid/dav");
    h.edit("vaultSync.username", "alice");
    h.edit("vaultSync.password", "synthetic");
    h.click("vaultSync.test");
    let ticket = h.last_id();
    h.expect(|c|matches!(c,Command::Sync(SyncCommand::TestWebDav{endpoint,username:Some(user),secret})if user=="alice" && endpoint=="https://example.invalid/dav" && *secret.0==*b"synthetic"));
    assert!(!h.submitted(|c| matches!(c, Command::Sync(SyncCommand::ConnectWebDav { .. }))));
    h.see("vaultSync.passed");
    h.click("vaultSync.history");
    h.click("vaultSync.connect");
    h.expect(|c|matches!(c,Command::Sync(SyncCommand::ConnectWebDav{test,scopes})if test.0==ticket.0 && scopes==&[Scope::Core,Scope::History].into()));
    h.core.sync.replace(SyncState::Ready {
        recovery_pending: false,
        consent: Consent(DisclosureProposal {
            revision: Revision(13),
            disclosure: Revision(8),
            config: SyncConfig {
                destination: Destination::Official,
                scopes: [Scope::Core].into(),
            },
        }),
        devices: vec![],
    });
    h.event(EventPayload::Changed(Feature::Sync));
    h.click("vaultSync.create");
    h.click("vaultSync.create");
    h.see("private phrase");
    h.click("modal.sections.general");
    h.click("modal.sections.cloudServices");
    assert!(!h.visible("private phrase"));
}

fn ready_sync() -> SyncState {
    SyncState::Ready {
        recovery_pending: false,
        consent: Consent(DisclosureProposal {
            revision: Revision(123),
            disclosure: Revision(2),
            config: SyncConfig {
                destination: Destination::Official,
                scopes: [Scope::Core].into(),
            },
        }),
        devices: vec![],
    }
}

#[test]
fn credentials_are_isolated_and_late_secrets_require_acknowledgement() {
    let mut h = Harness::open();
    h.core.sync.replace(ready_sync());
    h.click("shell.footer.settings");
    h.click("modal.sections.cloudServices");
    h.click("vaultSync.alreadySetUp");
    h.click("vaultSync.recover");
    h.edit("vaultSync.phrase", "recovery");
    h.click("vaultSync.back");
    h.click("vaultSync.changeMethod");
    h.click("vaultSync.customServer");
    h.edit("vaultSync.url", "https://example.invalid/dav");
    h.click("vaultSync.test");
    assert!(!h.submitted(|c|matches!(c,Command::Sync(SyncCommand::ConfigureWebDav{secret,..}|SyncCommand::TestWebDav{secret,..}) if !secret.0.is_empty())));
    h.click("vaultSync.back");
    h.click("vaultSync.customServer");
    h.edit("vaultSync.password", "dav only");
    h.click("vaultSync.back");
    h.click("vaultSync.back");
    h.click("vaultSync.alreadySetUp");
    h.click("vaultSync.recover");
    assert!(h.disabled("vaultSync.recover"));
    assert!(!h.submitted(|c| matches!(
        c,
        Command::Sync(SyncCommand::Perform(
            SyncOperation::Recover(_) | SyncOperation::RecoverWithReceipt { .. }
        ))
    )));
    h.click("vaultSync.back");
    let gate = h.defer();
    h.click("vaultSync.create");
    h.click("vaultSync.create");
    h.click("modal.sections.general");
    h.release(gate);
    assert!(!h.visible("private phrase"));
    h.click("modal.sections.cloudServices");
    h.click("vaultSync.saveKey");
    h.see("private phrase");
    h.click("vaultSync.saved");
    assert!(!h.visible("private phrase"));
    h.click("vaultSync.alreadySetUp");
    h.click("vaultSync.pair");
    h.edit("vaultSync.address", "fixture-vault");
    h.edit("vaultSync.pin", "123456");
    h.click("vaultSync.newRequest");
    h.see("private pairing");
    assert!(!h.visible("vaultSync.saveKey"));
}

#[test]
fn unsaved_recovery_after_restart_requires_explicit_private_retrieval_and_matching_ack() {
    let mut h = Harness::open();
    let mut state = ready_sync();
    if let SyncState::Ready {
        recovery_pending, ..
    } = &mut state
    {
        *recovery_pending = true;
    }
    h.core.sync.replace(state);
    h.click("shell.footer.settings");
    h.click("modal.sections.cloudServices");
    assert!(!h.visible("private phrase"));
    assert!(!h.submitted(|cmd| matches!(
        cmd,
        Command::Sync(SyncCommand::Perform(SyncOperation::ResumeRecovery))
    )));
    h.click("vaultSync.saveKey");
    h.see("private phrase");
    let receipt = h.last_id();
    let gate = h.defer();
    h.click("vaultSync.saved");
    h.expect(|cmd|matches!(cmd,Command::Sync(SyncCommand::Perform(SyncOperation::AcknowledgeRecovery(id))) if id.0==[receipt.0 as u8;16]));
    h.see("private phrase");
    h.release(gate);
    assert!(!h.visible("private phrase"));
}

#[test]
fn consent_renewal_retires_visible_and_pending_private_results_then_allows_resume() {
    let mut h = Harness::open();
    h.core.sync.replace(ready_sync());
    h.click("shell.footer.settings");
    h.click("modal.sections.cloudServices");
    let gate = h.defer();
    h.click("vaultSync.alreadySetUp");
    h.click("vaultSync.pair");
    h.edit("vaultSync.address", "fixture-vault");
    h.edit("vaultSync.pin", "123456");
    h.click("vaultSync.newRequest");
    h.click("vaultSync.create");
    h.click("vaultSync.create");
    h.see("private phrase");
    let old = h.last_id();
    let SyncState::Ready {
        mut consent,
        devices,
        ..
    } = ready_sync()
    else {
        unreachable!()
    };
    consent.0.config.scopes.insert(Scope::History);
    consent.0.revision = Revision(124);
    h.core
        .sync
        .replace(SyncState::AwaitingDisclosure(consent.0.clone()));
    h.event(EventPayload::Changed(Feature::Sync));
    assert!(!h.visible("private phrase"));
    assert!(!h.visible("vaultSync.saved"));
    h.click("vaultSync.accept");
    h.core.sync.replace(SyncState::Ready {
        consent,
        devices,
        recovery_pending: true,
    });
    h.event(EventPayload::Changed(Feature::Sync));
    h.release(gate);
    assert!(!h.visible("private pairing"));
    h.click("vaultSync.saveKey");
    h.expect(|c| {
        matches!(
            c,
            Command::Sync(SyncCommand::Perform(SyncOperation::ResumeRecovery))
        )
    });
    let fresh = h.last_id();
    h.see("private phrase");
    h.click("vaultSync.saved");
    h.expect(|c|matches!(c,Command::Sync(SyncCommand::Perform(SyncOperation::AcknowledgeRecovery(id))) if id.0==[fresh.0 as u8;16]));
    assert!(!h.submitted(|c|matches!(c,Command::Sync(SyncCommand::Perform(SyncOperation::AcknowledgeRecovery(id))) if id.0==[old.0 as u8;16])));
    assert!(!h.visible("private phrase"));
}

#[test]
fn hidden_during_recovery_or_coalesced_consent_keeps_the_previous_receipt_private() {
    let mut h = Harness::open();
    h.core.sync.replace(ready_sync());
    h.click("shell.footer.settings");
    h.click("modal.sections.cloudServices");
    let pending = h.defer();
    h.click("vaultSync.create");
    h.click("vaultSync.create");
    h.host(openless_desktop_views::HostEvent::MainHidden);
    h.host(openless_desktop_views::HostEvent::Reactivated);
    h.release(pending);
    assert!(!h.visible("private phrase"));
    h.click("vaultSync.saveKey");
    h.see("private phrase");
    let SyncState::Ready {
        mut consent,
        devices,
        ..
    } = ready_sync()
    else {
        unreachable!()
    };
    consent.0.revision = Revision(125);
    h.core.sync.replace(SyncState::Ready {
        consent,
        devices,
        recovery_pending: true,
    });
    h.event(EventPayload::Changed(Feature::Sync));
    assert!(!h.visible("private phrase"));
    h.click("vaultSync.saveKey");
    h.expect(|c| {
        matches!(
            c,
            Command::Sync(SyncCommand::Perform(SyncOperation::ResumeRecovery))
        )
    });
}

#[test]
fn setup_guides_users_through_explicit_cloud_choices_and_scoped_consent() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.cloudServices");
    h.see("1 / 3");
    h.see("vaultSync.chooseMethod");
    h.see("vaultSync.official");
    h.click("vaultSync.customServer");
    h.see("vaultSync.test");
    assert!(!h.visible("vaultSync.connect"));
    h.click("vaultSync.back");
    assert!(!h.submitted(|c| matches!(c, Command::Sync(_))));
    h.core.sync.replace(ready_sync());
    h.event(EventPayload::Changed(Feature::Sync));
    h.see("2 / 3");
    h.see("vaultSync.chooseVault");
    h.click("vaultSync.create");
    h.click("vaultSync.create");
    h.see("3 / 3");
    h.see("private phrase");
    h.click("vaultSync.saved");
    assert!(!h.visible("private phrase"));
}

#[test]
fn official_authorization_and_tested_custom_server_are_distinct_cancellable_flows() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.cloudServices");
    h.click("vaultSync.official");
    h.see("BVXT-2027");
    h.click("common.copy");
    h.click("marketplace.oauth.openBrowserBtn");
    let verification = h.effects();
    assert!(
        verification
            .iter()
            .any(|e| matches!(e,Effect::Copy(s) if s=="BVXT-2027"))
    );
    assert!(
        verification
            .iter()
            .any(|e| matches!(e,Effect::OpenUrl(s) if s=="https://example.invalid/auth"))
    );
    h.expect(|c| matches!(c, Command::Sync(SyncCommand::SignIn(SyncSignIn::Begin))));
    assert!(!h.submitted(|c| matches!(
        c,
        Command::Marketplace(MarketplaceCommand::BeginSignIn)
            | Command::Sync(SyncCommand::Configure { .. })
    )));
    h.click("common.cancel");
    h.expect(|c| {
        matches!(
            c,
            Command::Sync(SyncCommand::SignIn(SyncSignIn::Cancel(SyncFlowId(621))))
        )
    });
    h.click("vaultSync.customServer");
    h.edit("vaultSync.url", "https://example.invalid/one");
    h.edit("vaultSync.password", "first");
    let gate = h.defer();
    h.click("vaultSync.test");
    let old = h.last_id();
    h.click("vaultSync.back");
    h.release(gate);
    h.expect(|c| matches!(c,Command::Sync(SyncCommand::DiscardWebDav(id)) if id.0==old.0));
    assert!(!h.visible("vaultSync.passed"));
    h.click("vaultSync.official");
    h.host(openless_desktop_views::HostEvent::Tick {
        now: WallTimestamp(15_000),
        uptime: MonotonicTick(2_000_000_000),
    });
    h.expect(|c| {
        matches!(
            c,
            Command::Sync(SyncCommand::SignIn(SyncSignIn::Poll(SyncFlowId(621))))
        )
    });
    h.expect(|c|matches!(c,Command::Sync(SyncCommand::Configure{destination:DestinationInput::Official,scopes}) if scopes==&[Scope::Core].into()));
    assert!(!h.visible("BVXT-2027"));
}

#[test]
fn guide_restore_opens_private_join_without_offering_to_replace_existing_cloud_data() {
    let mut h = Harness::open();
    let mut guide = h.core.guide.get();
    guide.step = Some(GuideStep::Welcome);
    guide.steps = vec![GuideStep::Welcome];
    guide.action = GuideAction::Continue;
    h.core.guide.replace(guide);
    h.core.sync.replace(ready_sync());
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.click("desktopGuide.restoreFromCloud");
    assert!(!h.visible("vaultSync.create"));
    h.click("vaultSync.recover");
    h.see("vaultSync.noAnchor");
    h.edit("vaultSync.phrase", "fixture key");
    h.edit("vaultSync.optionalReceipt", "synthetic receipt");
    h.click("vaultSync.recover");
    h.expect(|c|matches!(c,Command::Sync(SyncCommand::Perform(SyncOperation::RecoverWithReceipt{phrase,receipt:Some(r),passphrase:None}))if *phrase.0==*b"fixture key"&&*r.0==*b"synthetic receipt"));
    h.expect(|c| {
        matches!(
            c,
            Command::Sync(SyncCommand::Perform(SyncOperation::Synchronize))
        )
    });
    assert!(!h.visible("vaultSync.phrase"));
    h.see("desktopGuide.restoreFromCloud");
}

#[test]
fn cloud_controls_target_actual_device_and_require_scoped_disclosure() {
    let mut h = Harness::open();
    let mut state = ready_sync();
    let SyncState::Ready {
        devices, consent, ..
    } = &mut state
    else {
        unreachable!()
    };
    *devices = vec![DeviceId(3), DeviceId(19)];
    let details = SyncDetails {
        current_device: Some(DeviceId(3)),
        config: Some(consent.0.config.clone()),
        ..Default::default()
    };
    h.core.sync_details.replace(details.clone());
    h.core.sync.replace(state);
    h.click("shell.footer.settings");
    h.click("modal.sections.cloudServices");
    h.see("vaultSync.thisDevice");
    assert!(!h.visible("vaultSync.startSync"));
    h.click("vaultSync.revoke");
    h.click("common.confirmAction");
    h.expect(|c| {
        matches!(
            c,
            Command::Sync(SyncCommand::Perform(SyncOperation::Revoke(DeviceId(19))))
        )
    });
    h.click("vaultSync.credentials");
    h.expect(|c|matches!(c,Command::Sync(SyncCommand::Configure{destination:DestinationInput::Official,scopes}) if scopes==&[Scope::Core,Scope::Credentials].into()));
    assert!(!h.submitted(|c| matches!(c, Command::Sync(SyncCommand::AcceptDisclosure { .. }))));
    h.core.sync_details.replace(SyncDetails {
        locked: true,
        passphrase_required: true,
        ..details
    });
    h.event(EventPayload::Changed(Feature::Sync));
    h.see("vaultSync.locked");
    h.click("vaultSync.unlock");
    h.edit("vaultSync.old", "private unlock");
    h.click("vaultSync.unlock");
    h.expect(|c|matches!(c,Command::Sync(SyncCommand::Perform(SyncOperation::Unlock(input))) if *input.0==*b"private unlock"));
}

fn locked_cloud(h: &mut Harness) {
    let state = ready_sync();
    let SyncState::Ready { ref consent, .. } = state else {
        unreachable!()
    };
    h.core.sync_details.replace(SyncDetails {
        account: Some(SyncAccount {
            username: "orchard".into(),
        }),
        config: Some(consent.0.config.clone()),
        current_device: Some(DeviceId(15)),
        binding: Some(SyncBinding {
            revision: Revision(123),
            generation: Generation(61),
        }),
        locked: true,
        passphrase_required: true,
        ..Default::default()
    });
    h.core.sync.replace(state);
    h.click("shell.footer.settings");
    h.click("modal.sections.cloudServices");
    h.click("vaultSync.lost");
    h.click("vaultSync.recover");
    h.see("vaultSync.reconnectHint");
    h.see("vaultSync.noAnchor");
    h.edit("vaultSync.phrase", "fixture recovery key");
}

fn unbind_cloud(h: &mut Harness) {
    h.core.sync_details.replace(SyncDetails {
        account: Some(SyncAccount {
            username: "orchard".into(),
        }),
        ..Default::default()
    });
    h.core.sync.replace(SyncState::Disconnected);
    h.event(EventPayload::Changed(Feature::Sync));
}

#[test]
fn checked_key_requires_same_service_fresh_consent_and_an_explicit_resume() {
    let mut h = Harness::open();
    locked_cloud(&mut h);
    assert!(!h.submitted(|c| matches!(c, Command::Sync(SyncCommand::Disconnect))));
    let gate = h.defer();
    h.click("vaultSync.checkAndDisconnect");
    let request = h.last_id();
    h.expect(|c|matches!(c,Command::Sync(SyncCommand::Perform(SyncOperation::CheckRecovery{binding,phrase,receipt:None,passphrase:None}))if binding.generation==Generation(61)&&binding.revision==Revision(123)&&*phrase.0==*b"fixture recovery key"));
    unbind_cloud(&mut h);
    h.release(gate);
    h.see("vaultSync.reconnect");
    assert!(!h.visible("vaultSync.customServer"));
    h.click("vaultSync.official");
    h.expect(|c| {
        matches!(
            c,
            Command::Sync(SyncCommand::Configure {
                destination: DestinationInput::Official,
                ..
            })
        )
    });
    let SyncState::Ready {
        mut consent,
        devices,
        ..
    } = ready_sync()
    else {
        unreachable!()
    };
    consent.0.revision = Revision(147);
    h.core
        .sync
        .replace(SyncState::AwaitingDisclosure(consent.0.clone()));
    h.event(EventPayload::Changed(Feature::Sync));
    h.click("vaultSync.accept");
    h.core.sync.replace(SyncState::Ready {
        recovery_pending: false,
        consent,
        devices,
    });
    h.event(EventPayload::Changed(Feature::Sync));
    assert!(!h.visible("vaultSync.create"));
    assert!(!h.submitted(|c| matches!(
        c,
        Command::Sync(SyncCommand::Perform(SyncOperation::CompleteRecovery(_)))
    )));
    h.click("vaultSync.recover");
    h.expect(|c|matches!(c,Command::Sync(SyncCommand::Perform(SyncOperation::CompleteRecovery(t))) if t.0==[request.0 as u8;16]));
}

#[test]
fn checked_keys_are_revoked_on_cancel_timeout_or_late_result_after_navigation() {
    for transition in ["cancel", "timeout", "hide"] {
        let mut h = Harness::open();
        locked_cloud(&mut h);
        let gate = h.defer();
        h.click("vaultSync.checkAndDisconnect");
        let request = h.last_id();
        unbind_cloud(&mut h);
        if transition == "hide" {
            h.click("modal.sections.general")
        }
        h.release(gate);
        match transition {
            "cancel" => h.click("common.cancel"),
            "timeout" => h.host(openless_desktop_views::HostEvent::Tick {
                now: WallTimestamp(800_000),
                uptime: MonotonicTick(601_000_000_000),
            }),
            _ => h.click("modal.sections.cloudServices"),
        }
        h.expect(|c|matches!(c,Command::Sync(SyncCommand::DiscardRecovery(token)) if token.0==[request.0 as u8;16]));
        assert!(!h.visible("vaultSync.reconnect"));
        assert!(!h.submitted(|c| matches!(
            c,
            Command::Sync(SyncCommand::Perform(SyncOperation::CompleteRecovery(_)))
        )));
    }
}

#[test]
fn verification_time_does_not_consume_the_returned_recovery_window() {
    let mut h = Harness::open();
    locked_cloud(&mut h);
    let verification = h.defer();
    h.click("vaultSync.checkAndDisconnect");
    let request = h.last_id();
    let tick = |seconds: u64| openless_desktop_views::HostEvent::Tick {
        now: WallTimestamp(400 + seconds as i64 * 1_000),
        uptime: MonotonicTick(1_000 + seconds * 1_000_000_000),
    };
    h.host(tick(30));
    unbind_cloud(&mut h);
    h.release(verification);
    for elapsed in [601, 629] {
        h.host(tick(elapsed));
        h.see("vaultSync.reconnect");
        assert!(!h.submitted(|c| matches!(c, Command::Sync(SyncCommand::DiscardRecovery(_)))));
    }
    h.host(tick(630));
    h.see("vaultSync.reconnectExpired");
    h.expect(|c| matches!(c, Command::Sync(SyncCommand::DiscardRecovery(t)) if t.0 == [request.0 as u8; 16]));
}

#[test]
fn recovery_gets_full_ten_minutes_after_a_slow_verification() {
    for delivery in [45, 629, 631] {
        let mut h = Harness::open();
        locked_cloud(&mut h);
        let verification = h.defer();
        let receipt = h.defer_recovery_delivery();
        h.click("vaultSync.checkAndDisconnect");
        let request = h.last_id();
        let tick = |seconds: i64| openless_desktop_views::HostEvent::Tick {
            now: WallTimestamp(seconds * 1000),
            uptime: MonotonicTick(seconds as u64 * 1_000_000_000),
        };
        h.host(tick(30));
        unbind_cloud(&mut h);
        h.release(verification);
        h.host(tick(delivery));
        h.release(receipt);
        if delivery < 630 {
            h.host(tick(629));
            h.see("vaultSync.reconnect");
            assert!(!h.submitted(|c| matches!(c, Command::Sync(SyncCommand::DiscardRecovery(_)))));
            h.host(tick(630));
        }
        h.see("vaultSync.reconnectExpired");
        assert!(!h.visible("vaultSync.reconnect"));
        h.expect(
            |c| matches!(c,Command::Sync(SyncCommand::DiscardRecovery(t)) if t.0==[request.0 as u8;16]),
        );
    }
}

#[test]
fn stale_code_actions_cannot_open_or_copy_expired_or_reissued_sync_credentials() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.cloudServices");
    h.click("vaultSync.official");
    let copy = h.delayed_click("common.copy");
    let open = h.delayed_click("marketplace.oauth.openBrowserBtn");
    let renewed = h.delayed_click("marketplace.oauth.openBrowserBtn");
    let poll = h.defer();
    h.host(openless_desktop_views::HostEvent::Tick {
        now: WallTimestamp(1_000_000),
        uptime: MonotonicTick(1_000_000_000_000),
    });
    copy(&mut h);
    open(&mut h);
    assert!(!h.visible("BVXT-2027"));
    assert!(
        !h.effects()
            .iter()
            .any(|v| matches!(v, Effect::Copy(_) | Effect::OpenUrl(_)))
    );
    h.click("common.cancel");
    h.core.login_expiry.replace(WallTimestamp(1_012_000));
    h.click("vaultSync.official");
    h.see("BVXT-2027");
    renewed(&mut h);
    assert!(!h.effects().iter().any(|v| matches!(v, Effect::OpenUrl(_))));
    h.click("marketplace.oauth.openBrowserBtn");
    assert!(
        h.effects()
            .iter()
            .any(|v| matches!(v,Effect::OpenUrl(s)if s=="https://example.invalid/auth"))
    );
    h.click("common.cancel");
    h.release(poll);
}
