use super::*;

fn ready_state(now: Instant) -> RegistrationState {
    let mut reg = RegistrationState::new(42, 1);
    assert_eq!(
        reg.reset_for_session(Some(":1.1".into())),
        RegistrationAction::RequestName("org.kde.StatusNotifierItem-42-1".into())
    );
    reg.mark_request_name_sent(1, now);
    assert_eq!(
        reg.on_reply_request_name(1, Ok(REQUEST_NAME_PRIMARY_OWNER)),
        RegistrationAction::InstallMatches("org.kde.StatusNotifierItem-42-1".into())
    );
    reg.mark_add_matches_sent(vec![2, 3, 4], now);
    assert_eq!(reg.on_reply_add_match(2, true), RegistrationAction::None);
    assert_eq!(reg.on_reply_add_match(4, true), RegistrationAction::None);
    assert_eq!(
        reg.on_reply_add_match(3, true),
        RegistrationAction::GetNameOwner
    );
    reg
}

#[test]
fn registration_waits_for_absent_watcher_and_registers_when_it_appears() {
    let now = Instant::now();
    let mut reg = ready_state(now);
    reg.mark_get_name_owner_sent(5, now);
    assert_eq!(
        reg.on_reply_get_name_owner(
            5,
            Err(Some("org.freedesktop.DBus.Error.NameHasNoOwner")),
            now
        ),
        RegistrationAction::None
    );
    assert!(!reg.is_registered());
    assert_eq!(
        reg.on_tick(now + Duration::from_secs(10)),
        RegistrationAction::None
    );

    assert_eq!(
        reg.on_watcher_owner_changed(Some(":1.20".into())),
        RegistrationAction::Register(":1.20".into())
    );
    reg.mark_register_sent(":1.20".into(), 6, now);
    assert_eq!(
        reg.on_reply_register(6, Ok(()), now),
        RegistrationAction::None
    );
    assert!(reg.is_registered());
}

#[test]
fn registration_reregisters_on_watcher_restart_and_ignores_stale_reply() {
    let now = Instant::now();
    let mut reg = ready_state(now);
    reg.mark_get_name_owner_sent(5, now);
    assert_eq!(
        reg.on_reply_get_name_owner(5, Ok(":1.10".into()), now),
        RegistrationAction::Register(":1.10".into())
    );
    reg.mark_register_sent(":1.10".into(), 6, now);

    assert_eq!(
        reg.on_watcher_owner_changed(Some(":1.20".into())),
        RegistrationAction::Register(":1.20".into())
    );
    reg.mark_register_sent(":1.20".into(), 7, now);
    assert_eq!(
        reg.on_reply_register(6, Ok(()), now),
        RegistrationAction::None
    );
    assert!(!reg.is_registered());

    assert_eq!(
        reg.on_reply_register(7, Ok(()), now),
        RegistrationAction::None
    );
    assert!(reg.is_registered());

    assert_eq!(reg.on_watcher_owner_changed(None), RegistrationAction::None);
    assert!(!reg.is_registered());
}

#[test]
fn registration_rechecks_items_on_host_restart() {
    let now = Instant::now();
    let mut reg = ready_state(now);
    reg.mark_get_name_owner_sent(5, now);
    assert_eq!(
        reg.on_reply_get_name_owner(5, Ok(":1.10".into()), now),
        RegistrationAction::Register(":1.10".into())
    );
    reg.mark_register_sent(":1.10".into(), 6, now);
    reg.on_reply_register(6, Ok(()), now);

    assert_eq!(
        reg.on_host_registered(Some(":1.99")),
        RegistrationAction::None
    );
    assert_eq!(
        reg.on_host_registered(Some(":1.10")),
        RegistrationAction::CheckRegisteredItems(":1.10".into())
    );
    reg.mark_check_items_sent(":1.10".into(), 7, now);
    assert_eq!(
        reg.on_reply_check_items(
            7,
            Ok(vec![
                "org.kde.StatusNotifierItem-42-1/StatusNotifierItem".into()
            ]),
            now
        ),
        RegistrationAction::None
    );
    assert!(reg.is_registered());

    assert_eq!(
        reg.on_host_registered(Some(":1.10")),
        RegistrationAction::CheckRegisteredItems(":1.10".into())
    );
    reg.mark_check_items_sent(":1.10".into(), 8, now);
    assert_eq!(
        reg.on_reply_check_items(
            8,
            Ok(vec![
                "org.kde.StatusNotifierItem-42-10/StatusNotifierItem".into()
            ]),
            now
        ),
        RegistrationAction::Register(":1.10".into())
    );
    assert!(!reg.is_registered());
}

#[test]
fn registration_backs_off_on_errors_and_resets_for_new_watcher() {
    let now = Instant::now();
    let mut reg = ready_state(now);
    reg.mark_get_name_owner_sent(5, now);
    assert_eq!(
        reg.on_reply_get_name_owner(5, Ok(":1.10".into()), now),
        RegistrationAction::Register(":1.10".into())
    );
    reg.mark_register_sent(":1.10".into(), 6, now);
    reg.on_reply_register(6, Err(Some("org.freedesktop.DBus.Error.Failed")), now);
    assert_eq!(
        reg.poll_timeout(now + Duration::from_millis(450), Duration::from_secs(1)),
        Duration::from_millis(50)
    );
    assert_eq!(
        reg.on_tick(now + Duration::from_millis(499)),
        RegistrationAction::None
    );
    assert_eq!(
        reg.on_tick(now + INITIAL_RETRY_DELAY),
        RegistrationAction::Register(":1.10".into())
    );

    let second = now + INITIAL_RETRY_DELAY;
    reg.mark_register_sent(":1.10".into(), 7, second);
    reg.on_reply_register(7, Err(Some("org.freedesktop.DBus.Error.Failed")), second);
    assert_eq!(
        reg.on_tick(second + INITIAL_RETRY_DELAY),
        RegistrationAction::None
    );
    assert_eq!(
        reg.on_watcher_owner_changed(Some(":1.11".into())),
        RegistrationAction::Register(":1.11".into())
    );
    assert_eq!(reg.retry_delay, INITIAL_RETRY_DELAY);
}

#[test]
fn registration_handles_name_exists_and_name_lost() {
    let now = Instant::now();
    let mut reg = RegistrationState::new(42, 1);
    assert_eq!(
        reg.reset_for_session(Some(":1.1".into())),
        RegistrationAction::RequestName("org.kde.StatusNotifierItem-42-1".into())
    );
    reg.mark_request_name_sent(1, now);
    assert_eq!(
        reg.on_reply_request_name(1, Ok(REQUEST_NAME_EXISTS)),
        RegistrationAction::RequestName("org.kde.StatusNotifierItem-42-2".into())
    );
    reg.mark_request_name_sent(2, now);
    assert_eq!(
        reg.on_reply_request_name(2, Ok(REQUEST_NAME_ALREADY_OWNER)),
        RegistrationAction::InstallMatches("org.kde.StatusNotifierItem-42-2".into())
    );
    assert_eq!(
        reg.on_name_lost("org.kde.StatusNotifierItem-42-2"),
        RegistrationAction::Reconnect
    );
    assert!(!reg.is_registered());
}

#[test]
fn registered_items_match_exact_bus_name_or_object_path() {
    let items = vec![
        "org.kde.StatusNotifierItem-42-10/StatusNotifierItem".to_string(),
        ":1.90/StatusNotifierItem".to_string(),
    ];
    assert!(!registered_items_contains(
        &items,
        "org.kde.StatusNotifierItem-42-1",
        Some(":1.9")
    ));
    assert!(registered_items_contains(
        &items,
        "org.kde.StatusNotifierItem-42-10",
        None
    ));
    assert!(registered_items_contains(
        &items,
        "org.kde.StatusNotifierItem-99-1",
        Some(":1.90")
    ));
}
