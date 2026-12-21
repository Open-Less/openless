//! Bounded bus I/O and reconnect loop. Only this thread owns the channel.
use super::*;
use crate::session_bus::{BUS as DBUS_NAME, BUS_PATH as DBUS_PATH};
use crate::tray::menu::{handle_method_call, tray_icon_pixmaps, IconPixmaps};

static NEXT_INSTANCE_ID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

struct BusSession {
    channel: dbus::channel::Channel,
    reg: RegistrationState,
}

fn send_request_name(channel: &dbus::channel::Channel, service_name: &str) -> Result<u32, ()> {
    let mut msg = dbus::Message::new_method_call(DBUS_NAME, DBUS_PATH, DBUS_NAME, "RequestName")
        .map_err(|_| ())?
        .append2(service_name, DBUS_NAME_FLAG_DO_NOT_QUEUE);
    msg.set_auto_start(false);
    channel.send(msg)
}

fn send_add_matches(channel: &dbus::channel::Channel, service_name: &str) -> Result<Vec<u32>, ()> {
    let rules = [
        format!(
            "type='signal',sender='{DBUS_NAME}',path='{DBUS_PATH}',interface='{DBUS_NAME}',member='NameOwnerChanged',arg0='{WATCHER_NAME}'"
        ),
        format!(
            "type='signal',path='{WATCHER_PATH}',interface='{WATCHER_INTERFACE}',member='StatusNotifierHostRegistered'"
        ),
        format!(
            "type='signal',sender='{DBUS_NAME}',path='{DBUS_PATH}',interface='{DBUS_NAME}',member='NameLost',arg0='{service_name}'"
        ),
    ];
    let mut serials = Vec::with_capacity(rules.len());
    for rule in rules {
        let mut msg = dbus::Message::new_method_call(DBUS_NAME, DBUS_PATH, DBUS_NAME, "AddMatch")
            .map_err(|_| ())?
            .append1(rule);
        msg.set_auto_start(false);
        serials.push(channel.send(msg)?);
    }
    Ok(serials)
}

fn send_get_name_owner(channel: &dbus::channel::Channel) -> Result<u32, ()> {
    let mut msg = dbus::Message::new_method_call(DBUS_NAME, DBUS_PATH, DBUS_NAME, "GetNameOwner")
        .map_err(|_| ())?
        .append1(WATCHER_NAME);
    msg.set_auto_start(false);
    channel.send(msg)
}

fn send_register_item(
    channel: &dbus::channel::Channel,
    owner: &str,
    service_name: &str,
) -> Result<u32, ()> {
    let mut msg = dbus::Message::new_method_call(
        owner,
        WATCHER_PATH,
        WATCHER_INTERFACE,
        "RegisterStatusNotifierItem",
    )
    .map_err(|_| ())?
    .append1(service_name);
    msg.set_auto_start(false);
    channel.send(msg)
}

fn send_check_registered_items(channel: &dbus::channel::Channel, owner: &str) -> Result<u32, ()> {
    let mut msg = dbus::Message::new_method_call(owner, WATCHER_PATH, DBUS_PROPERTIES, "Get")
        .map_err(|_| ())?
        .append2(WATCHER_INTERFACE, "RegisteredStatusNotifierItems");
    msg.set_auto_start(false);
    channel.send(msg)
}

fn send_layout_updated(channel: &dbus::channel::Channel, revision: u32) -> Result<(), ()> {
    let signal = dbus::Message::new_signal(MENU_PATH, MENU_INTERFACE, "LayoutUpdated")
        .map_err(|_| ())?
        .append2(revision, 0i32);
    channel.send(signal).map(|_| ())
}

fn dispatch_registration_action(
    session: &mut BusSession,
    action: RegistrationAction,
    now: Instant,
) -> bool {
    match action {
        RegistrationAction::None => true,
        RegistrationAction::Reconnect => false,
        RegistrationAction::RequestName(name) => {
            let Ok(serial) = send_request_name(&session.channel, &name) else {
                return false;
            };
            session.reg.mark_request_name_sent(serial, now);
            true
        }
        RegistrationAction::InstallMatches(name) => {
            let Ok(serials) = send_add_matches(&session.channel, &name) else {
                return false;
            };
            session.reg.mark_add_matches_sent(serials, now);
            true
        }
        RegistrationAction::GetNameOwner => {
            let Ok(serial) = send_get_name_owner(&session.channel) else {
                return false;
            };
            session.reg.mark_get_name_owner_sent(serial, now);
            true
        }
        RegistrationAction::Register(owner) => {
            let Ok(serial) =
                send_register_item(&session.channel, &owner, &session.reg.service_name)
            else {
                return false;
            };
            session.reg.mark_register_sent(owner, serial, now);
            true
        }
        RegistrationAction::CheckRegisteredItems(owner) => {
            let Ok(serial) = send_check_registered_items(&session.channel, &owner) else {
                return false;
            };
            session.reg.mark_check_items_sent(owner, serial, now);
            true
        }
    }
}

fn wait_before_reconnect(
    shutdown: &AtomicBool,
    control_rx: &mpsc::Receiver<TrayControl>,
    menu: &Mutex<TrayMenuState>,
    menu_dirty: &mut bool,
    delay: Duration,
) -> bool {
    let retry_at = Instant::now() + delay;
    while !shutdown.load(Ordering::Acquire) {
        if drain_controls(control_rx, menu, menu_dirty).is_none() {
            return false;
        }
        let remaining = retry_at.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return true;
        }
        std::thread::sleep(remaining.min(PROCESS_INTERVAL));
    }
    false
}

fn drain_controls(
    control_rx: &mpsc::Receiver<TrayControl>,
    menu: &Mutex<TrayMenuState>,
    menu_dirty: &mut bool,
) -> Option<u32> {
    let mut should_shutdown = false;
    let mut changed = false;
    while let Ok(control) = control_rx.try_recv() {
        let outcome = menu
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .apply_control(control);
        match outcome {
            ControlOutcome::Unchanged => {}
            ControlOutcome::Updated => changed = true,
            ControlOutcome::Shutdown => {
                should_shutdown = true;
                break;
            }
        }
    }
    if should_shutdown {
        return None;
    }
    if changed {
        *menu_dirty = true;
    }
    Some(
        menu.lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .revision,
    )
}

fn handle_bus_message(
    mut message: dbus::Message,
    session: &mut BusSession,
    menu: &Arc<Mutex<TrayMenuState>>,
    commands: &mpsc::Sender<TrayCommand>,
    icon: &IconPixmaps,
    command_waker: &std::thread::Thread,
    now: Instant,
) -> bool {
    match message.msg_type() {
        dbus::MessageType::MethodCall => {
            if let Some(reply) = handle_method_call(&message, menu, commands, icon, command_waker) {
                if session.channel.send(reply).is_err() {
                    return false;
                }
            }
            true
        }
        dbus::MessageType::MethodReturn => {
            let Some(serial) = message.get_reply_serial() else {
                return true;
            };
            let action = match session.reg.pending.as_ref() {
                Some(PendingCall::RequestName { .. }) => {
                    let result = message
                        .read1::<u32>()
                        .map_err(|_| Some("org.freedesktop.DBus.Error.InvalidArgs"));
                    session.reg.on_reply_request_name(serial, result)
                }
                Some(PendingCall::AddMatch { .. }) => session.reg.on_reply_add_match(serial, true),
                Some(PendingCall::GetNameOwner { .. }) => {
                    let result = message
                        .read1::<String>()
                        .map_err(|_| Some("org.freedesktop.DBus.Error.InvalidArgs"));
                    session.reg.on_reply_get_name_owner(serial, result, now)
                }
                Some(PendingCall::Register { .. }) => {
                    session.reg.on_reply_register(serial, Ok(()), now)
                }
                Some(PendingCall::CheckRegisteredItems { .. }) => {
                    let result = message
                        .read1::<dbus::arg::Variant<Vec<String>>>()
                        .map(|value| value.0)
                        .map_err(|_| Some("org.freedesktop.DBus.Error.InvalidArgs"));
                    session.reg.on_reply_check_items(serial, result, now)
                }
                None => RegistrationAction::None,
            };
            dispatch_registration_action(session, action, now)
        }
        dbus::MessageType::Error => {
            let Some(serial) = message.get_reply_serial() else {
                return true;
            };
            let err_name = message
                .as_result()
                .err()
                .and_then(|error| error.name().map(str::to_owned));
            let action = match session.reg.pending.as_ref() {
                Some(PendingCall::RequestName { .. }) => session
                    .reg
                    .on_reply_request_name(serial, Err(err_name.as_deref())),
                Some(PendingCall::AddMatch { .. }) => session.reg.on_reply_add_match(serial, false),
                Some(PendingCall::GetNameOwner { .. }) => {
                    session
                        .reg
                        .on_reply_get_name_owner(serial, Err(err_name.as_deref()), now)
                }
                Some(PendingCall::Register { .. }) => {
                    session
                        .reg
                        .on_reply_register(serial, Err(err_name.as_deref()), now)
                }
                Some(PendingCall::CheckRegisteredItems { .. }) => {
                    session
                        .reg
                        .on_reply_check_items(serial, Err(err_name.as_deref()), now)
                }
                None => RegistrationAction::None,
            };
            dispatch_registration_action(session, action, now)
        }
        dbus::MessageType::Signal => {
            let sender = message.sender().map(|value| value.to_string());
            let path = message.path().map(|value| value.to_string());
            let interface = message.interface().map(|value| value.to_string());
            let member = message.member().map(|value| value.to_string());
            let action = match (
                sender.as_deref(),
                path.as_deref(),
                interface.as_deref(),
                member.as_deref(),
            ) {
                (Some(DBUS_NAME), Some(DBUS_PATH), Some(DBUS_NAME), Some("NameOwnerChanged")) => {
                    if let Ok((name, _old, new_owner)) = message.read3::<String, String, String>() {
                        if name == WATCHER_NAME {
                            let next = (!new_owner.is_empty()).then_some(new_owner);
                            session.reg.on_watcher_owner_changed(next)
                        } else {
                            RegistrationAction::None
                        }
                    } else {
                        RegistrationAction::None
                    }
                }
                (Some(DBUS_NAME), Some(DBUS_PATH), Some(DBUS_NAME), Some("NameLost")) => {
                    if let Ok(name) = message.read1::<String>() {
                        session.reg.on_name_lost(&name)
                    } else {
                        RegistrationAction::None
                    }
                }
                (
                    _,
                    Some(WATCHER_PATH),
                    Some(WATCHER_INTERFACE),
                    Some("StatusNotifierHostRegistered"),
                ) => session.reg.on_host_registered(sender.as_deref()),
                _ => RegistrationAction::None,
            };
            dispatch_registration_action(session, action, now)
        }
    }
}

pub(in crate::tray) fn run(
    command_tx: mpsc::Sender<TrayCommand>,
    control_rx: mpsc::Receiver<TrayControl>,
    shutdown: Arc<AtomicBool>,
    registered: Arc<AtomicBool>,
    command_waker: std::thread::Thread,
) -> Result<(), TrayError> {
    let icon = tray_icon_pixmaps()?;
    let menu = Arc::new(Mutex::new(TrayMenuState::default()));
    let mut reg = RegistrationState::new(
        std::process::id(),
        NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed),
    );
    let mut menu_dirty = false;
    let mut connect_delay = INITIAL_RETRY_DELAY;
    let mut logged_connect_error = false;
    let mut logged_registered = false;

    while !shutdown.load(Ordering::Acquire) {
        let Some(_revision) = drain_controls(&control_rx, &menu, &mut menu_dirty) else {
            return Ok(());
        };
        let (channel, unique_name) = match crate::session_bus::connect_channel(
            Instant::now() + REGISTRATION_TIMEOUT,
            Some(&shutdown),
        ) {
            Ok(channel) => {
                connect_delay = INITIAL_RETRY_DELAY;
                logged_connect_error = false;
                channel
            }
            Err(error) => {
                registered.store(false, Ordering::Release);
                if !logged_connect_error {
                    log::warn!("[linux] tray session bus unavailable, will retry: {error:?}");
                    logged_connect_error = true;
                }
                let delay = connect_delay;
                connect_delay = connect_delay.saturating_mul(2).min(MAX_RETRY_DELAY);
                if !wait_before_reconnect(&shutdown, &control_rx, &menu, &mut menu_dirty, delay) {
                    return Ok(());
                }
                continue;
            }
        };

        let init_action = reg.reset_for_session(Some(unique_name));
        let mut session = BusSession { channel, reg };
        let mut connected = dispatch_registration_action(&mut session, init_action, Instant::now());
        registered.store(session.reg.is_registered(), Ordering::Release);

        while connected && !shutdown.load(Ordering::Acquire) {
            let Some(revision) = drain_controls(&control_rx, &menu, &mut menu_dirty) else {
                return Ok(());
            };
            if menu_dirty && session.reg.name_owned {
                if send_layout_updated(&session.channel, revision).is_ok() {
                    menu_dirty = false;
                } else {
                    connected = false;
                    break;
                }
            }
            let now = Instant::now();
            let tick_action = session.reg.on_tick(now);
            if !dispatch_registration_action(&mut session, tick_action, now) {
                connected = false;
                break;
            }
            let is_registered = session.reg.is_registered();
            registered.store(is_registered, Ordering::Release);
            if is_registered != logged_registered {
                logged_registered = is_registered;
                if is_registered {
                    log::info!(
                        "[linux] tray registered as {} with watcher {}",
                        session.reg.service_name,
                        session.reg.registered_owner.as_deref().unwrap_or("")
                    );
                } else {
                    log::info!("[linux] tray watcher lost; waiting to re-register");
                }
            }

            let wait = session.reg.poll_timeout(Instant::now(), PROCESS_INTERVAL);
            if session.channel.read_write(Some(wait)).is_err() || !session.channel.is_connected() {
                connected = false;
                break;
            }
            while let Some(message) = session.channel.pop_message() {
                if !handle_bus_message(
                    message,
                    &mut session,
                    &menu,
                    &command_tx,
                    &icon,
                    &command_waker,
                    Instant::now(),
                ) {
                    connected = false;
                    break;
                }
            }
            if !session.channel.is_connected() {
                connected = false;
            }
            registered.store(session.reg.is_registered(), Ordering::Release);
        }

        reg = session.reg;
        registered.store(false, Ordering::Release);
        if logged_registered {
            logged_registered = false;
            log::info!("[linux] tray bus disconnected; will reconnect and re-register");
        }
        let delay = connect_delay;
        connect_delay = connect_delay.saturating_mul(2).min(MAX_RETRY_DELAY);
        if !wait_before_reconnect(&shutdown, &control_rx, &menu, &mut menu_dirty, delay) {
            return Ok(());
        }
    }
    Ok(())
}
