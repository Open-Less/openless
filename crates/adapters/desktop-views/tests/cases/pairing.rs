use super::*;

#[test]
fn remote_pairing_private_pin_and_disconnect_use_the_selected_device() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("settings.generalPages.phoneTitle");
    h.expect(|c| matches!(c, Command::GenerateRemotePin));
    h.see("100001");
    h.see("https://example.invalid:8765");
    h.see("AB-CD");
    h.see("Tablet");
    h.click("settings.remoteInput.revoke");
    h.click("common.confirmAction");
    h.expect(|c| {
        matches!(
            c,
            Command::Remote(remote::RemoteCommand::Revoke(DeviceId(143)))
        )
    });
    h.core
        .remote
        .replace(remote::RemoteState::Paired(DeviceId(143)));
    h.event(EventPayload::Changed(Feature::Remote));
    h.click("settings.remoteInput.disconnect");
    h.expect(|c| {
        matches!(
            c,
            Command::Remote(remote::RemoteCommand::Disconnect(DeviceId(143)))
        )
    });
    assert!(!h.visible("100001"));
    h.core.remote.replace(remote::RemoteState::Offline);
    h.event(EventPayload::Changed(Feature::Remote));
    h.see("Phone");
    h.click("settings.remoteInput.forgetDevices");
    assert!(!h.submitted(|c| matches!(c, Command::Remote(remote::RemoteCommand::ForgetAll))));
    h.click("common.confirmAction");
    h.expect(|c| matches!(c, Command::Remote(remote::RemoteCommand::ForgetAll)));
}

#[test]
fn generated_pairing_code_never_crosses_page_generations() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    let gate = h.defer();
    h.click("settings.generalPages.phoneTitle");
    h.click("modal.sections.privacy");
    h.release(gate);
    assert!(!h.visible("100001"));
    h.click("modal.sections.general");
    h.click("settings.generalPages.phoneTitle");
    h.see("100002");
    assert!(!h.visible("100001"));
    h.core.remote.replace(remote::RemoteState::Pairing {
        generation: Generation(100002),
        expires_at: MonotonicTick(20_000),
    });
    h.event(EventPayload::Changed(Feature::Remote));
    h.host(openless_desktop_views::HostEvent::Tick {
        now: WallTimestamp(2),
        uptime: MonotonicTick(20_001),
    });
    h.see("100003");
    assert!(!h.visible("100002"));
}

#[test]
fn pairing_restarts_before_timer_tick_and_late_private_results_stay_hidden() {
    let mut h = Harness::open();
    h.click("shell.footer.settings");
    h.click("settings.generalPages.phoneTitle");
    h.see("100001");
    h.event(EventPayload::Changed(Feature::Remote));
    h.core.remote.replace(remote::RemoteState::Offline);
    let gate = h.defer();
    h.event(EventPayload::Changed(Feature::Remote));
    assert!(!h.visible("100001"));
    h.core.receiver_running.replace(false);
    h.core.remote.replace(remote::RemoteState::Offline);
    h.event(EventPayload::Changed(Feature::Remote));
    h.release(gate);
    assert!(!h.visible("100002"));
    h.see("settings.remoteInput.waitingStart");
    h.core.receiver_running.replace(true);
    h.event(EventPayload::Changed(Feature::Remote));
    h.see("100003");
    h.event(EventPayload::Changed(Feature::Remote));
    h.see("100003");
    h.core.remote.replace(remote::RemoteState::Pairing {
        generation: Generation(997),
        expires_at: MonotonicTick(300_000_000_000),
    });
    h.event(EventPayload::Changed(Feature::Remote));
    h.see("100004");
    assert!(!h.visible("100003"));
    h.host(openless_desktop_views::HostEvent::MainHidden);
    h.event(EventPayload::Changed(Feature::Remote));
    assert!(!h.visible("100004"));
    assert_eq!(h.core.pin_number.get(), 100004);
    h.host(openless_desktop_views::HostEvent::Reactivated);
    h.see("100005");
}
