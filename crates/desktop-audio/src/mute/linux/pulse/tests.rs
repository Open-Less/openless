use super::*;
use std::io::BufReader;

const TEST_BUDGETS: Budgets = Budgets {
    startup: Duration::from_millis(250),
    restore: Duration::from_millis(250),
};

fn dummy_sink(index: u32, name: &str, muted: bool) -> protocol::SinkInfo {
    let mut sink = protocol::SinkInfo::new_dummy(index);
    sink.name = CString::new(name).unwrap();
    sink.owner_module_index = Some(7);
    sink.muted = muted;
    sink
}

struct MockPeer {
    sock: BufReader<UnixStream>,
    version: u16,
}

impl MockPeer {
    fn new(stream: UnixStream) -> Self {
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        Self {
            sock: BufReader::new(stream),
            version: protocol::MAX_VERSION,
        }
    }

    fn read_cmd(&mut self) -> Option<(u32, Command)> {
        match protocol::read_command_message(&mut self.sock, self.version) {
            Ok(cmd) => Some(cmd),
            Err(protocol::ProtocolError::Io(err))
                if matches!(
                    err.kind(),
                    io::ErrorKind::UnexpectedEof
                        | io::ErrorKind::ConnectionReset
                        | io::ErrorKind::BrokenPipe
                ) =>
            {
                None
            }
            Err(err) => panic!("mock peer read error: {err:?}"),
        }
    }

    fn reply<R: CommandReply>(&mut self, seq: u32, reply: &R) {
        protocol::write_reply_message(self.sock.get_mut(), seq, reply, self.version).unwrap();
    }

    fn ack(&mut self, seq: u32) {
        protocol::write_ack_message(self.sock.get_mut(), seq).unwrap();
    }

    fn error(&mut self, seq: u32, error: protocol::PulseError) {
        protocol::write_error(self.sock.get_mut(), seq, &error).unwrap();
    }

    fn send_sink_event(&mut self, event_type: protocol::SubscriptionEventType, index: u32) {
        let cmd = Command::SubscribeEvent(protocol::SubscriptionEvent {
            event_facility: protocol::SubscriptionEventFacility::Sink,
            event_type,
            index: Some(index),
        });
        protocol::write_command_message(self.sock.get_mut(), u32::MAX, &cmd, self.version).unwrap();
    }

    fn reply_with_sink_event<R: CommandReply>(
        &mut self,
        seq: u32,
        reply: &R,
        event_type: protocol::SubscriptionEventType,
        index: u32,
    ) {
        use std::io::Write;
        let mut buf = Vec::new();
        protocol::write_reply_message(&mut buf, seq, reply, self.version).unwrap();
        let event = Command::SubscribeEvent(protocol::SubscriptionEvent {
            event_facility: protocol::SubscriptionEventFacility::Sink,
            event_type,
            index: Some(index),
        });
        protocol::write_command_message(&mut buf, u32::MAX, &event, self.version).unwrap();
        self.sock.get_mut().write_all(&buf).unwrap();
    }

    fn handshake(&mut self) {
        let (seq, cmd) = self.read_cmd().expect("auth command");
        assert!(matches!(cmd, Command::Auth(_)));
        self.reply(
            seq,
            &protocol::AuthReply {
                version: self.version,
                use_memfd: false,
                use_shm: false,
            },
        );
        let (seq, cmd) = self.read_cmd().expect("set client name");
        assert!(matches!(cmd, Command::SetClientName(_)));
        self.reply(seq, &protocol::SetClientNameReply { client_id: 11 });
        let (seq, cmd) = self.read_cmd().expect("subscribe");
        assert_eq!(cmd, Command::Subscribe(protocol::SubscriptionMask::SINK));
        self.ack(seq);
    }

    fn accept_activation(&mut self, index: u32, name: &str) {
        self.handshake();
        let (seq, _) = self.read_cmd().unwrap();
        self.reply(seq, &dummy_sink(index, name, false));
        let (seq, _) = self.read_cmd().unwrap();
        self.ack(seq);
        let (seq, _) = self.read_cmd().unwrap();
        self.reply(seq, &dummy_sink(index, name, true));
    }

    fn expect_unmute(&mut self, index: u32) {
        let (seq, cmd) = self.read_cmd().unwrap();
        assert_eq!(
            cmd,
            Command::SetSinkMute(protocol::SetDeviceMuteParams {
                device_index: Some(index),
                device_name: None,
                mute: false,
            })
        );
        self.ack(seq);
    }
}

fn activate_pair(
    cancelled: &impl Fn() -> bool,
    budgets: Budgets,
    server_fn: impl FnOnce(MockPeer) + Send + 'static,
) -> (Result<Option<PulseMute>, String>, JoinHandle<()>) {
    let (client, server) = UnixStream::pair().unwrap();
    let handle = thread::spawn(move || server_fn(MockPeer::new(server)));
    let deadline = Instant::now() + budgets.startup;
    let res = activate_on_stream(client, Vec::new(), budgets, deadline, cancelled);
    (res, handle)
}

#[test]
fn pulse_mute_is_send() {
    fn assert_send<T: Send>() {}
    assert_send::<PulseMute>();
}

#[test]
fn already_muted_sink_returns_none_without_mutating() {
    let (res, server) = activate_pair(&|| false, TEST_BUDGETS, |mut peer| {
        peer.handshake();
        let (seq, cmd) = peer.read_cmd().unwrap();
        assert!(matches!(cmd, Command::GetSinkInfo(_)));
        peer.reply(seq, &dummy_sink(42, "speakers", true));
        assert!(peer.read_cmd().is_none(), "must not send SetSinkMute");
    });
    assert!(res.unwrap().is_none());
    server.join().unwrap();
}

#[test]
fn pre_mute_change_event_re_reads_and_skips_when_already_muted() {
    let (res, server) = activate_pair(&|| false, TEST_BUDGETS, |mut peer| {
        peer.handshake();
        let (seq, _) = peer.read_cmd().unwrap();
        peer.reply_with_sink_event(
            seq,
            &dummy_sink(42, "speakers", false),
            protocol::SubscriptionEventType::Changed,
            42,
        );

        let (seq, cmd) = peer.read_cmd().unwrap();
        assert_eq!(
            cmd,
            Command::GetSinkInfo(protocol::GetSinkInfo {
                index: Some(42),
                name: None,
            })
        );
        peer.reply(seq, &dummy_sink(42, "speakers", true));
        assert!(peer.read_cmd().is_none(), "must not send SetSinkMute");
    });
    assert!(res.unwrap().is_none());
    server.join().unwrap();
}

#[test]
fn activate_and_drop_mutes_and_restores_original_sink_by_index() {
    let (res, server) = activate_pair(&|| false, TEST_BUDGETS, |mut peer| {
        peer.handshake();
        let (seq, cmd) = peer.read_cmd().unwrap();
        assert_eq!(
            cmd,
            Command::GetSinkInfo(protocol::GetSinkInfo {
                index: None,
                name: Some(protocol::DEFAULT_SINK.to_owned()),
            })
        );
        peer.reply(seq, &dummy_sink(42, "speakers", false));

        let (seq, cmd) = peer.read_cmd().unwrap();
        assert_eq!(
            cmd,
            Command::SetSinkMute(protocol::SetDeviceMuteParams {
                device_index: Some(42),
                device_name: None,
                mute: true,
            })
        );
        peer.send_sink_event(protocol::SubscriptionEventType::Changed, 42);
        peer.ack(seq);

        let (seq, cmd) = peer.read_cmd().unwrap();
        assert_eq!(
            cmd,
            Command::GetSinkInfo(protocol::GetSinkInfo {
                index: Some(42),
                name: None,
            })
        );
        peer.reply(seq, &dummy_sink(42, "speakers", true));

        let (seq, cmd) = peer.read_cmd().unwrap();
        assert_eq!(
            cmd,
            Command::GetSinkInfo(protocol::GetSinkInfo {
                index: Some(42),
                name: None,
            })
        );
        peer.reply(seq, &dummy_sink(42, "speakers", true));
        peer.expect_unmute(42);
    });
    let guard = res.unwrap().expect("must return Some(PulseMute)");
    drop(guard);
    server.join().unwrap();
}

#[test]
fn user_unmute_then_remute_relinquishes_restore_ownership() {
    let (done_tx, done_rx) = mpsc::channel();
    let (res, server) = activate_pair(&|| false, TEST_BUDGETS, move |mut peer| {
        peer.accept_activation(42, "speakers");

        // User unmutes sink 42 during recording.
        peer.send_sink_event(protocol::SubscriptionEventType::Changed, 42);
        let (seq, cmd) = peer.read_cmd().unwrap();
        assert_eq!(
            cmd,
            Command::GetSinkInfo(protocol::GetSinkInfo {
                index: Some(42),
                name: None,
            })
        );
        peer.reply(seq, &dummy_sink(42, "speakers", false));

        // Watcher relinquishes ownership and closes without sending SetSinkMute(false).
        assert!(peer.read_cmd().is_none());
        let _ = done_tx.send(());
    });
    let guard = res.unwrap().expect("active mute guard");
    done_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    drop(guard);
    server.join().unwrap();
}

#[test]
fn harmless_sink_change_while_muted_preserves_restore_ownership() {
    let (probe_done_tx, probe_done_rx) = mpsc::channel();
    let (res, server) = activate_pair(&|| false, TEST_BUDGETS, move |mut peer| {
        peer.accept_activation(42, "speakers");
        peer.send_sink_event(protocol::SubscriptionEventType::Removed, 99);
        peer.send_sink_event(protocol::SubscriptionEventType::Changed, 42);
        let (seq, _) = peer.read_cmd().unwrap();
        peer.reply(seq, &dummy_sink(42, "speakers", true));
        let _ = probe_done_tx.send(());

        let (seq, _) = peer.read_cmd().unwrap();
        peer.reply(seq, &dummy_sink(42, "speakers", true));
        peer.expect_unmute(42);
    });
    let guard = res.unwrap().expect("active mute guard");
    probe_done_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    drop(guard);
    server.join().unwrap();
}

#[test]
fn removed_sink_relinquishes_ownership_and_never_restores() {
    let (closed_tx, closed_rx) = mpsc::channel();
    let (res, server) = activate_pair(&|| false, TEST_BUDGETS, move |mut peer| {
        peer.accept_activation(42, "speakers");
        peer.send_sink_event(protocol::SubscriptionEventType::Removed, 42);
        assert!(peer.read_cmd().is_none());
        let _ = closed_tx.send(());
    });
    let guard = res.unwrap().expect("active mute guard");
    closed_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    drop(guard);
    server.join().unwrap();
}

#[test]
fn replaced_sink_identity_at_drop_prevents_cross_device_restore() {
    let (res, server) = activate_pair(&|| false, TEST_BUDGETS, |mut peer| {
        peer.accept_activation(42, "speakers");
        let (seq, _) = peer.read_cmd().unwrap();
        peer.reply(seq, &dummy_sink(42, "usb-headset", true));
        assert!(peer.read_cmd().is_none(), "must not unmute mismatched sink");
    });
    let guard = res.unwrap().expect("active mute guard");
    drop(guard);
    server.join().unwrap();
}

#[test]
fn in_flight_probe_racing_with_drop_honors_unmute_without_framing_desync() {
    let (probe_seen_tx, probe_seen_rx) = mpsc::channel();
    let (drop_started_tx, drop_started_rx) = mpsc::channel();
    let (res, server) = activate_pair(&|| false, TEST_BUDGETS, move |mut peer| {
        peer.accept_activation(42, "speakers");
        peer.send_sink_event(protocol::SubscriptionEventType::Changed, 42);
        let (probe_seq, cmd) = peer.read_cmd().unwrap();
        assert!(matches!(cmd, Command::GetSinkInfo(_)));
        let _ = probe_seen_tx.send(());
        drop_started_rx
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        thread::sleep(Duration::from_millis(20));
        peer.reply(probe_seq, &dummy_sink(42, "speakers", false));
        assert!(
            peer.read_cmd().is_none(),
            "must not unmute after in-flight probe reported unmuted"
        );
    });
    let guard = res.unwrap().expect("active mute guard");
    probe_seen_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let _ = drop_started_tx.send(());
    drop(guard);
    server.join().unwrap();
}

#[test]
fn timeout_after_mute_sent_rolls_back_same_sink() {
    let budgets = Budgets {
        startup: Duration::from_millis(120),
        restore: Duration::from_millis(400),
    };
    let (res, server) = activate_pair(&|| false, budgets, |mut peer| {
        peer.handshake();
        let (seq, _) = peer.read_cmd().unwrap();
        peer.reply(seq, &dummy_sink(42, "speakers", false));

        let (mute_seq, _) = peer.read_cmd().unwrap();
        thread::sleep(Duration::from_millis(160));
        peer.ack(mute_seq);

        let (seq, _) = peer.read_cmd().unwrap();
        peer.reply(seq, &dummy_sink(42, "speakers", true));
        peer.expect_unmute(42);
    });
    assert!(res.is_err());
    server.join().unwrap();
}

#[test]
fn timeout_during_confirm_readback_reuses_in_flight_reply_and_rolls_back() {
    let budgets = Budgets {
        startup: Duration::from_millis(120),
        restore: Duration::from_millis(400),
    };
    let (res, server) = activate_pair(&|| false, budgets, |mut peer| {
        peer.handshake();
        let (seq, _) = peer.read_cmd().unwrap();
        peer.reply(seq, &dummy_sink(42, "speakers", false));
        let (seq, _) = peer.read_cmd().unwrap();
        peer.ack(seq);

        let (confirm_seq, _) = peer.read_cmd().unwrap();
        thread::sleep(Duration::from_millis(160));
        peer.reply(confirm_seq, &dummy_sink(42, "speakers", true));
        peer.expect_unmute(42);
    });
    assert!(res.is_err());
    server.join().unwrap();
}

#[test]
fn cancellation_before_and_after_mute_is_handled_safely() {
    let cancel_before = Arc::new(AtomicBool::new(false));
    let server_cancel = Arc::clone(&cancel_before);
    let (res, server) = activate_pair(
        &|| cancel_before.load(Ordering::Acquire),
        TEST_BUDGETS,
        move |mut peer| {
            peer.handshake();
            let (_, command) = peer.read_cmd().unwrap();
            assert!(matches!(command, Command::GetSinkInfo(_)));
            // Cancel during the read and wait for EOF. An attempted reply
            // would race the client's expected close and can hit EPIPE.
            server_cancel.store(true, Ordering::Release);
            assert!(
                peer.read_cmd().is_none(),
                "cancelled activation must not send SetSinkMute"
            );
        },
    );
    assert!(res.unwrap().is_none());
    server.join().unwrap();

    let cancel_after = Arc::new(AtomicBool::new(false));
    let server_cancel = Arc::clone(&cancel_after);
    let (res, server) = activate_pair(
        &|| cancel_after.load(Ordering::Acquire),
        TEST_BUDGETS,
        move |mut peer| {
            peer.handshake();
            let (seq, _) = peer.read_cmd().unwrap();
            peer.reply(seq, &dummy_sink(42, "speakers", false));
            let (mute_seq, _) = peer.read_cmd().unwrap();
            server_cancel.store(true, Ordering::Release);
            thread::sleep(Duration::from_millis(40));
            peer.ack(mute_seq);

            let (seq, _) = peer.read_cmd().unwrap();
            peer.reply(seq, &dummy_sink(42, "speakers", true));
            peer.expect_unmute(42);
        },
    );
    assert!(res.unwrap().is_none());
    server.join().unwrap();
}

#[test]
fn interleaved_subscribe_events_do_not_break_replies_or_restore() {
    let (res, server) = activate_pair(&|| false, TEST_BUDGETS, |mut peer| {
        peer.handshake();
        let (seq, _) = peer.read_cmd().unwrap();
        peer.send_sink_event(protocol::SubscriptionEventType::New, 99);
        peer.reply(seq, &dummy_sink(42, "speakers", false));

        let (seq, _) = peer.read_cmd().unwrap();
        peer.send_sink_event(protocol::SubscriptionEventType::Changed, 42);
        peer.send_sink_event(protocol::SubscriptionEventType::Removed, 99);
        peer.ack(seq);

        let (seq, _) = peer.read_cmd().unwrap();
        peer.send_sink_event(protocol::SubscriptionEventType::Changed, 42);
        peer.reply(seq, &dummy_sink(42, "speakers", true));

        let (seq, _) = peer.read_cmd().unwrap();
        peer.send_sink_event(protocol::SubscriptionEventType::Changed, 42);
        peer.reply(seq, &dummy_sink(42, "speakers", true));

        let (seq, _) = peer.read_cmd().unwrap();
        peer.send_sink_event(protocol::SubscriptionEventType::Changed, 42);
        peer.ack(seq);
    });
    let guard = res.unwrap().expect("active mute guard");
    drop(guard);
    server.join().unwrap();
}

#[test]
fn server_rejection_on_set_mute_does_not_attempt_rollback() {
    let (res, server) = activate_pair(&|| false, TEST_BUDGETS, |mut peer| {
        peer.handshake();
        let (seq, _) = peer.read_cmd().unwrap();
        peer.reply(seq, &dummy_sink(42, "speakers", false));
        let (seq, _) = peer.read_cmd().unwrap();
        peer.error(seq, protocol::PulseError::AccessDenied);
        assert!(peer.read_cmd().is_none());
    });
    assert!(res.is_err());
    server.join().unwrap();
}

#[test]
fn hung_server_bounds_both_startup_and_drop() {
    let budgets = Budgets {
        startup: Duration::from_millis(80),
        restore: Duration::from_millis(80),
    };
    let (client, _hung_server) = UnixStream::pair().unwrap();
    let started = Instant::now();
    let res = activate_on_stream(
        client,
        Vec::new(),
        budgets,
        Instant::now() + budgets.startup,
        &|| false,
    );
    assert!(res.is_err());
    assert!(started.elapsed() < Duration::from_secs(1));

    let (hold_tx, hold_rx) = mpsc::channel();
    let (res, server) = activate_pair(&|| false, budgets, move |mut peer| {
        peer.accept_activation(42, "speakers");
        let _ = hold_rx.recv_timeout(Duration::from_secs(2));
    });
    let guard = res.unwrap().expect("active mute guard");
    let drop_started = Instant::now();
    drop(guard);
    assert!(drop_started.elapsed() < Duration::from_secs(1));
    let _ = hold_tx.send(());
    server.join().unwrap();
}

#[test]
fn fallback_to_server_info_when_default_sink_alias_returns_no_entity() {
    let (res, server) = activate_pair(&|| false, TEST_BUDGETS, |mut peer| {
        peer.handshake();
        let (seq, _) = peer.read_cmd().unwrap();
        peer.error(seq, protocol::PulseError::NoEntity);

        let (seq, cmd) = peer.read_cmd().unwrap();
        assert_eq!(cmd, Command::GetServerInfo);
        peer.reply(
            seq,
            &protocol::ServerInfo {
                default_sink_name: Some(CString::new("legacy-sink").unwrap()),
                ..Default::default()
            },
        );

        let (seq, cmd) = peer.read_cmd().unwrap();
        assert_eq!(
            cmd,
            Command::GetSinkInfo(protocol::GetSinkInfo {
                index: None,
                name: Some(CString::new("legacy-sink").unwrap()),
            })
        );
        peer.reply(seq, &dummy_sink(7, "legacy-sink", false));

        let (seq, _) = peer.read_cmd().unwrap();
        peer.ack(seq);
        let (seq, _) = peer.read_cmd().unwrap();
        peer.reply(seq, &dummy_sink(7, "legacy-sink", true));

        let (seq, _) = peer.read_cmd().unwrap();
        peer.reply(seq, &dummy_sink(7, "legacy-sink", true));
        peer.expect_unmute(7);
    });
    let guard = res.unwrap().expect("active mute guard");
    drop(guard);
    server.join().unwrap();
}

#[test]
fn server_disconnect_during_watch_exits_cleanly() {
    let (res, server) = activate_pair(&|| false, TEST_BUDGETS, |mut peer| {
        peer.accept_activation(42, "speakers");
    });
    let guard = res.unwrap().expect("active mute guard");
    server.join().unwrap();
    let drop_started = Instant::now();
    drop(guard);
    assert!(drop_started.elapsed() < Duration::from_secs(1));
}

#[test]
fn bounded_unix_connect_works_against_local_listener() {
    use std::os::unix::net::UnixListener;

    let dir = std::env::temp_dir().join(format!(
        "openless-pulse-test-{}-{:?}",
        std::process::id(),
        thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sock_path = dir.join("native");
    let listener = UnixListener::bind(&sock_path).unwrap();

    let server = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut peer = MockPeer::new(stream);
        peer.handshake();
        let (seq, _) = peer.read_cmd().unwrap();
        peer.reply(seq, &dummy_sink(5, "local-sink", true));
    });

    let deadline = Instant::now() + TEST_BUDGETS.startup;
    let stream = match connect_unix_bounded(&sock_path, deadline, &|| false) {
        Ok(stream) => stream,
        Err(ConnectError::Cancelled) => panic!("unexpected cancel"),
        Err(ConnectError::Failed(err)) => panic!("connect failed: {err}"),
    };
    let guard = activate_on_stream(stream, Vec::new(), TEST_BUDGETS, deadline, &|| false).unwrap();
    assert!(guard.is_none());
    server.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
