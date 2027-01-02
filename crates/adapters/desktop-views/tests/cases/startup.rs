use super::*;

#[test]
fn actions_never_run_without_the_displayed_operation_confirmation() {
    let mut h = Harness::open();
    h.core
        .assist
        .replace(AssistState::AwaitingApproval(ActionProposal {
            operation: OperationId(23),
            action: Action::CodingAgent {
                instruction: "Format report".into(),
                workspace: LocationId(15),
            },
            risk: Risk::ModifiesState,
        }));
    h.event(EventPayload::Changed(Feature::Assist));
    h.surface(Surface::Assistant);
    h.see("Format report");
    assert!(!h.submitted(|c| matches!(c, Command::Assist(AssistCommand::Confirm(_)))));
    h.click("common.confirmAction");
    h.expect(|c| matches!(c, Command::Assist(AssistCommand::Confirm(OperationId(23)))));
}

#[test]
fn failure_notification_is_not_repeated_by_replayed_operation_events_and_expires() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("modal.sections.services");
    h.click("settings.channels.verify");
    let operation = h.last_id();
    h.event(EventPayload::OperationFailed {
        operation,
        error: OperationError::Provider(ProviderError::Authentication),
    });
    let count=h.effects().into_iter().filter(|e|matches!(e,Effect::Notify{message,..}if message=="settings.providers.errors.authFailed")).count();
    assert_eq!(count, 1);
    h.host(openless_desktop_views::HostEvent::Tick {
        now: WallTimestamp(15_000),
        uptime: MonotonicTick(5_000_000_000),
    });
    assert!(!h.visible("settings.providers.errors.authFailed"));
    h.click("desktop.notifications");
    h.see("settings.providers.errors.authFailed");
    h.click("desktop.notificationsClearAll");
    h.see("desktop.notificationsEmpty");
}

#[test]
fn closing_window_dismisses_private_results_without_returning_to_previous_dialog() {
    let mut h = Harness::open();
    h.route("nav.group.style", "nav.marketplace");
    h.click("marketplace.oauth.loginBtn");
    h.see("QX12");
    h.host(openless_desktop_views::HostEvent::Close(Surface::Main));
    assert!(!h.visible("QX12"));
    h.expect(|c| {
        matches!(
            c,
            Command::Marketplace(MarketplaceCommand::CancelSignIn(DeviceFlowId(5)))
        )
    });
    h.click("shell.footer.settings");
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
    h.click("modal.sections.cloudServices");
    h.click("vaultSync.create");
    h.click("vaultSync.create");
    h.see("private phrase");
    h.host(openless_desktop_views::HostEvent::Close(Surface::Main));
    assert!(!h.visible("private phrase"));
}

#[test]
fn late_binding_consumes_startup_once_and_reactivation_rechecks_grants() {
    let mut h = Harness::launch(None, true);
    h.see("modal.searchPlaceholder");
    h.expect(|c| {
        matches!(
            c,
            Command::Lifecycle(LifecycleCommand::AcknowledgeStartup(Generation(1)))
        )
    });
    h.host(openless_desktop_views::HostEvent::Reactivated);
    h.expect(|c| matches!(c, Command::Lifecycle(LifecycleCommand::RecheckPermissions)));
}

#[test]
fn live_settings_intent_is_consumed_across_permission_cycles_and_replay() {
    let mut h = Harness::open();
    let first = Generation(17);
    h.retain_settings(first);
    let gate = h.defer();
    h.event(EventPayload::OpenSettings(first));
    h.see("modal.searchPlaceholder");
    h.click("uiRefinement.back");
    h.click("nav.history");
    h.core.gate.replace(Some(Permission::Microphone));
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.core.gate.replace(None);
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.see("history.title");
    h.expect(
        |c| matches!(c, Command::Lifecycle(LifecycleCommand::AcknowledgeStartup(id)) if *id==first),
    );
    let second = Generation(18);
    h.retain_settings(second);
    h.event(EventPayload::OpenSettings(second));
    h.see("modal.searchPlaceholder");
    h.expect(|c|matches!(c, Command::Lifecycle(LifecycleCommand::AcknowledgeStartup(id)) if *id==second));
    h.click("uiRefinement.back");
    h.release(gate);
    h.event(EventPayload::OpenSettings(first));
    h.see("history.title");
}

fn notices(h: &mut Harness) -> Vec<String> {
    h.effects()
        .into_iter()
        .filter_map(|e| match e {
            Effect::Notify { message, .. } => Some(message),
            _ => None,
        })
        .collect()
}

#[test]
fn overlapping_startup_errors_have_independent_receipts_across_settings_and_cursor_gaps() {
    let mut h = Harness::open();
    let settings = Generation(120);
    h.retain_settings(settings);
    let first = h.defer();
    h.event(EventPayload::OpenSettings(settings));
    h.click("uiRefinement.back");
    h.click("nav.history");
    h.effects();
    let errors = h.defer();
    h.startup_error(Generation(121), OperationError::Unavailable);
    h.see("history.title");
    assert_eq!(notices(&mut h), ["common.operationFailed"]);
    h.expect(|c| {
        matches!(
            c,
            Command::Lifecycle(LifecycleCommand::AcknowledgeStartup(Generation(121)))
        )
    });
    h.gap();
    h.see("history.title");
    assert!(notices(&mut h).is_empty());
    assert!(h.core.startup.get().open_settings);
    assert_eq!(h.core.startup.get().errors, [OperationError::Unavailable]);
    h.startup_error(Generation(122), OperationError::DeliveryUnknown);
    assert_eq!(notices(&mut h), ["desktop.insertUnconfirmed"]);
    assert!(h.core.startup.get().errors.is_empty());
    h.release(errors);
    h.see("history.title");
    let next = Generation(123);
    h.retain_settings(next);
    let rapid = h.defer();
    h.event(EventPayload::OpenSettings(next));
    h.see("modal.searchPlaceholder");
    h.release(first);
    assert!(h.core.startup.get().open_settings);
    h.click("uiRefinement.back");
    h.core.gate.replace(Some(Permission::Microphone));
    h.event(EventPayload::Changed(Feature::Lifecycle));
    h.core.gate.replace(None);
    h.gap();
    h.see("history.title");
    h.release(rapid);
    assert!(!h.core.startup.get().open_settings);
    assert!(notices(&mut h).is_empty());
}

#[test]
fn lost_event_rebind_consumes_both_retained_notices_without_duplicating_navigation() {
    let mut h = Harness::open();
    h.core.startup.replace(StartupNotice {
        generation: Generation(501),
        open_settings: true,
        error_generation: Generation(502),
        errors: vec![OperationError::DeliveryUnknown],
    });
    h.gap();
    h.see("modal.searchPlaceholder");
    assert_eq!(notices(&mut h), ["desktop.insertUnconfirmed"]);
    assert!(!h.core.startup.get().open_settings);
    assert!(h.core.startup.get().errors.is_empty());
    h.click("uiRefinement.back");
    h.click("nav.history");
    h.gap();
    h.see("history.title");
    assert!(notices(&mut h).is_empty());
}
