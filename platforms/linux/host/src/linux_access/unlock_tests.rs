use super::*;
use crate::passive_secret::secret_service_absent;
use dbus::{
    arg::Variant,
    blocking::Connection,
    channel::{MatchingReceiver, Sender},
    message::MatchRule,
    Path,
};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc,
};

#[test]
fn unlock_protocol_is_bounded_and_cancellable() {
    private_service_bus("linux_access::unlock_tests::private_bus_child", false);
}

#[test]
fn activatable_but_not_running_secret_service_stays_on_keyring() {
    private_service_bus(
        "linux_access::unlock_tests::activatable_service_child",
        true,
    );
}

#[test]
fn rapid_passive_reads_reuse_connection_keep_owner_continuity_and_bound_hangs() {
    private_service_bus(
        "linux_access::unlock_tests::passive_read_reuse_and_continuity_child",
        false,
    );
}
fn private_service_bus(test: &str, activatable: bool) {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    let directory = tempfile::tempdir().unwrap();
    if activatable {
        std::fs::write(
            directory.path().join("org.freedesktop.secrets.service"),
            "[D-BUS Service]\nName=org.freedesktop.secrets\nExec=/bin/false\n",
        )
        .unwrap();
    }
    let config = directory.path().join("bus.conf");
    std::fs::write(&config, format!("<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen><auth>EXTERNAL</auth><servicedir>{}</servicedir><policy context=\"default\"><allow send_destination=\"*\"/><allow receive_sender=\"*\"/><allow own=\"*\"/></policy></busconfig>", directory.path().display())).unwrap();
    let mut daemon = Command::new("dbus-daemon")
        .arg("--nofork")
        .arg("--print-address=1")
        .arg(format!("--config-file={}", config.display()))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut address = String::new();
    BufReader::new(daemon.stdout.take().unwrap())
        .read_line(&mut address)
        .unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap());
    let guard = match test.rsplit("::").next().unwrap() {
        "activatable_service_child" => "OPENLESS_ACTIVATABLE_TEST",
        "passive_read_reuse_and_continuity_child" => "OPENLESS_PASSIVE_REUSE_TEST",
        "private_bus_child" => "OPENLESS_UNLOCK_PROTOCOL_TEST",
        "unlock_deadline_and_owner_exit_child" => "OPENLESS_UNLOCK_DEADLINE_TEST",
        name => panic!("Unknown fixture {name}"),
    };
    child
        .args(["--exact", test, "--nocapture"])
        .env(guard, "1")
        .env("DBUS_SESSION_BUS_ADDRESS", address.trim());
    let result = openless_linux_native::process::bounded_probe_output(
        &mut child,
        Duration::from_secs(12),
        65536,
    );
    let _ = daemon.kill();
    let _ = daemon.wait();
    let result = result.expect("activation fixture timed out");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
}
#[test]
fn activatable_service_child() {
    if std::env::var("OPENLESS_ACTIVATABLE_TEST").as_deref() != Ok("1") {
        return;
    }
    assert!(
        !secret_service_absent().unwrap(),
        "activatable wallet is not absent"
    );
    let directory = tempfile::tempdir().unwrap();
    let backend = crate::secret_backend::SecretBackend::open_with_tool(
        directory.path(),
        std::path::Path::new("/bin/false"),
    );
    assert!(backend.read("test", "key").is_err());
    assert_eq!(
        std::fs::read_to_string(directory.path().join("credential-backend")).unwrap(),
        "keyring\n"
    );
    assert!(!directory.path().join("credentials.encrypted").exists());
    let connection = Connection::new_session().unwrap();
    let result: Result<(String,), _> = connection
        .with_proxy(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            Duration::from_secs(1),
        )
        .method_call(
            "org.freedesktop.DBus",
            "GetNameOwner",
            ("org.freedesktop.secrets",),
        );
    assert_eq!(
        result.unwrap_err().name(),
        Some("org.freedesktop.DBus.Error.NameHasNoOwner"),
        "passive probe must not start the service"
    );
}
#[test]
fn bus_connection_failure_is_not_service_absence() {
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "linux_access::unlock_tests::broken_bus_child",
            "--nocapture",
        ])
        .env("OPENLESS_BROKEN_BUS_TEST", "1")
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            "unix:path=/nonexistent/openless-test-bus",
        )
        .status()
        .unwrap();
    assert!(result.success());
}
#[test]
fn broken_bus_child() {
    if std::env::var("OPENLESS_BROKEN_BUS_TEST").as_deref() != Ok("1") {
        return;
    }
    assert!(secret_service_absent().is_err());
    let directory = tempfile::tempdir().unwrap();
    let backend = crate::secret_backend::SecretBackend::open(directory.path());
    assert!(backend.read("test", "key").is_err());
    assert!(!directory.path().join("credential-backend").exists());
    std::fs::write(directory.path().join("credential-backend"), "keyring\n").unwrap();
    let restarted = crate::secret_backend::SecretBackend::open(directory.path());
    assert!(restarted.read("test", "key").is_err());
    assert!(restarted.write("test", "key", None).is_err());
    assert_eq!(
        std::fs::read_to_string(directory.path().join("credential-backend")).unwrap(),
        "keyring\n"
    );
}
#[test]
fn private_bus_child() {
    if std::env::var("OPENLESS_UNLOCK_PROTOCOL_TEST").as_deref() != Ok("1") {
        return;
    }
    assert!(secret_service_absent().unwrap());
    let delayed_directory = tempfile::tempdir().unwrap();
    let delayed = crate::secret_backend::SecretBackend::open_with_tool(
        delayed_directory.path(),
        std::path::Path::new("/bin/false"),
    );
    assert!(delayed.read("test", "key").is_err());
    assert!(
        !delayed_directory.path().join("credential-backend").exists(),
        "failed machine encryption must not pin a new store"
    );
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("credential-backend"), "keyring\n").unwrap();
    let backend = crate::secret_backend::SecretBackend::open(directory.path());
    let wrapping = openless_core::credentials::SyncSecretAccount::new(format!(
        "cloud-sync.e2ee.local.{}",
        "b".repeat(64)
    ))
    .unwrap();
    for account in ["provider", wrapping.as_str()] {
        assert!(backend
            .read(crate::credentials::KEYRING_SERVICE, account)
            .is_err());
        assert!(backend
            .write(crate::credentials::KEYRING_SERVICE, account, None)
            .is_err());
    }
    assert!(!directory.path().join("credentials.encrypted").exists());
    assert_eq!(
        std::fs::read_to_string(directory.path().join("credential-backend")).unwrap(),
        "keyring\n"
    );
    assert_sync_wallet_denied(directory.path());
    let racing_directory = tempfile::tempdir().unwrap();
    let helper = racing_directory.path().join("probe-fixture");
    std::fs::write(
        &helper,
        r#"#!/bin/sh
set -eu
root=$(dirname "$0")
case "$1" in
 encrypt)
  touch "$root/started"
  n=0
  while [ ! -f "$root/owner-ready" ]; do
   n=$((n+1)); [ "$n" -lt 200 ] || exit 1; sleep 0.01
  done
  printf '%s\n' "$5"; base64 ;;
 decrypt) read -r name; test "$name" = "$5"; base64 -d ;;
 *) exit 1 ;;
esac
"#,
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o700)).unwrap();
    let root = racing_directory.path().to_owned();
    let (release, hold) = std::sync::mpsc::channel();
    let late_owner = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(3);
        while !root.join("started").exists() {
            assert!(Instant::now() < deadline, "machine preflight did not start");
            std::thread::park_timeout(Duration::from_millis(1));
        }
        let connection = Connection::new_session().unwrap();
        connection
            .request_name("org.freedesktop.secrets", false, true, false)
            .unwrap();
        std::fs::write(root.join("owner-ready"), b"ready").unwrap();
        hold.recv_timeout(Duration::from_secs(4)).unwrap();
    });
    let racing =
        crate::secret_backend::SecretBackend::open_with_tool(racing_directory.path(), &helper);
    assert!(racing.read("test", "key").is_err());
    assert_eq!(
        std::fs::read_to_string(racing_directory.path().join("credential-backend")).unwrap(),
        "keyring\n"
    );
    release.send(()).unwrap();
    late_owner.join().unwrap();
    let mock = Connection::new_session().unwrap();
    mock.request_name("org.freedesktop.secrets", false, true, false)
        .unwrap();
    let phase = Arc::new(AtomicUsize::new(0));
    let locked = Arc::new(AtomicBool::new(true));
    let prompts = Arc::new(AtomicUsize::new(0));
    let dismissals = Arc::new(AtomicUsize::new(0));
    let unlocks = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let (p, l, prompt_count, dismiss_count, unlock_count) = (
        phase.clone(),
        locked.clone(),
        prompts.clone(),
        dismissals.clone(),
        unlocks.clone(),
    );
    const COLLECTION: &str = "/org/freedesktop/secrets/collection/test";
    const PROMPT: &str = "/org/freedesktop/secrets/prompt/test";
    mock.start_receive(
        MatchRule::new_method_call(),
        Box::new(move |message, connection| {
            let method = message.member().unwrap().to_string();
            let phase = p.load(Ordering::SeqCst);
            let reply = match method.as_str() {
                "ReadAlias" => message
                    .method_return()
                    .append1(Path::new(COLLECTION).unwrap()),
                "Get" => message
                    .method_return()
                    .append1(Variant(l.load(Ordering::SeqCst))),
                "Unlock" => {
                    assert_eq!(message.get_items()[0].signature(), "ao");
                    let (paths,): (Vec<Path<'static>>,) =
                        message.read1().map(|paths| (paths,)).unwrap();
                    assert_eq!(paths, vec![Path::new(COLLECTION).unwrap()]);
                    unlock_count.fetch_add(1, Ordering::SeqCst);
                    if phase == 3 {
                        l.store(false, Ordering::SeqCst);
                        message
                            .method_return()
                            .append2(paths, Path::new("/").unwrap())
                    } else {
                        message
                            .method_return()
                            .append2(Vec::<Path<'static>>::new(), Path::new(PROMPT).unwrap())
                    }
                }
                "Prompt" => {
                    prompt_count.fetch_add(1, Ordering::SeqCst);
                    if phase == 1 || phase == 2 {
                        if phase == 1 {
                            l.store(false, Ordering::SeqCst);
                        }
                        let signal = dbus::Message::new_signal(
                            PROMPT,
                            "org.freedesktop.Secret.Prompt",
                            "Completed",
                        )
                        .unwrap()
                        .append2(phase == 2, Variant(Vec::<Path<'static>>::new()));
                        connection.send(signal).unwrap();
                    }
                    if phase == 4 {
                        message.error(
                            &dbus::strings::ErrorName::new("org.freedesktop.DBus.Error.Failed")
                                .unwrap(),
                            &std::ffi::CString::new("Cannot show prompt").unwrap(),
                        )
                    } else {
                        message.method_return()
                    }
                }
                "Dismiss" => {
                    dismiss_count.fetch_add(1, Ordering::SeqCst);
                    message.method_return()
                }
                other => panic!("Unexpected wallet operation: {other}"),
            };
            connection.send(reply).unwrap();
            true
        }),
    );
    let done = stop.clone();
    let worker = std::thread::spawn(move || {
        while !done.load(Ordering::SeqCst) {
            mock.process(Duration::from_millis(5)).unwrap();
        }
    });
    assert!(!secret_service_absent().unwrap(), "locked is not absent");
    assert!(
        delayed.read("test", "key").is_err(),
        "late service is locked, not absent"
    );
    assert_eq!(
        std::fs::read_to_string(delayed_directory.path().join("credential-backend")).unwrap(),
        "keyring\n"
    );
    assert_sync_wallet_denied(directory.path());
    let start = Instant::now();
    assert_eq!(
        crate::passive_secret::read("test", "account")
            .unwrap_err()
            .code,
        openless_core::BackendErrorCode::VaultLocked
    );
    assert!(start.elapsed() < Duration::from_secs(1));
    assert_eq!(
        unlocks.load(Ordering::SeqCst),
        0,
        "passive read must never unlock"
    );

    let start = Instant::now();
    assert!(unlock_default_vault(Duration::from_millis(50)).is_err());
    assert!(start.elapsed() < Duration::from_secs(1));
    assert_eq!(dismissals.load(Ordering::SeqCst), 1);

    phase.store(1, Ordering::SeqCst);
    assert!(unlock_default_vault(Duration::from_secs(2)).is_ok());
    let count = prompts.load(Ordering::SeqCst);
    assert!(unlock_default_vault(Duration::from_secs(2)).is_ok());
    assert_eq!(
        prompts.load(Ordering::SeqCst),
        count,
        "ready wallets must not prompt"
    );

    locked.store(true, Ordering::SeqCst);
    phase.store(2, Ordering::SeqCst);
    assert!(
        unlock_default_vault(Duration::from_secs(2)).is_err(),
        "user dismissal is not success"
    );
    phase.store(3, Ordering::SeqCst);
    assert!(
        unlock_default_vault(Duration::from_secs(2)).is_ok(),
        "immediate Unlock without a prompt"
    );

    locked.store(true, Ordering::SeqCst);
    phase.store(4, Ordering::SeqCst);
    let count = dismissals.load(Ordering::SeqCst);
    assert!(unlock_default_vault(Duration::from_secs(2)).is_err());
    assert_eq!(
        dismissals.load(Ordering::SeqCst),
        count + 1,
        "failed Prompt must be dismissed"
    );

    phase.store(0, Ordering::SeqCst);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let count = prompts.load(Ordering::SeqCst);
        let dismissed = dismissals.load(Ordering::SeqCst);
        let task = tokio::spawn(unlock_default_vault_async(Duration::from_secs(30)));
        tokio::time::timeout(Duration::from_secs(2), async {
            while prompts.load(Ordering::SeqCst) == count {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(
            unlock_default_vault_async(Duration::from_secs(1))
                .await
                .unwrap_err()
                .code,
            openless_core::BackendErrorCode::Busy
        );
        task.abort();
        let _ = task.await;
        tokio::time::timeout(Duration::from_secs(2), async {
            while dismissals.load(Ordering::SeqCst) == dismissed {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
    });
    stop.store(true, Ordering::SeqCst);
    worker.join().unwrap();
}

#[test]
fn passive_read_reuse_and_continuity_child() {
    if std::env::var("OPENLESS_PASSIVE_REUSE_TEST").as_deref() != Ok("1") {
        return;
    }
    use dbus::blocking::stdintf::org_freedesktop_dbus::RequestNameReply;
    use std::collections::{HashMap, HashSet};
    use std::sync::{mpsc, Barrier, Mutex};

    const COLLECTION: &str = "/org/freedesktop/secrets/collection/test";
    const SESSION_COLLECTION: &str = "/org/freedesktop/secrets/collection/session";
    const ITEM: &str = "/org/freedesktop/secrets/collection/test/item";
    const SESSION_1: &str = "/org/freedesktop/secrets/session/test1";
    const SESSION_2: &str = "/org/freedesktop/secrets/session/test2";

    let mock_1 = Connection::new_session().unwrap();
    assert_eq!(
        mock_1
            .request_name("org.freedesktop.secrets", true, true, false)
            .unwrap(),
        RequestNameReply::PrimaryOwner
    );

    let senders = Arc::new(Mutex::new(HashSet::<String>::new()));
    let registered_senders = Arc::new(Mutex::new(HashSet::<String>::new()));
    let search_before_registration = Arc::new(AtomicUsize::new(0));
    let unexpected = Arc::new(AtomicUsize::new(0));
    let search_calls = Arc::new(AtomicUsize::new(0));
    let close_calls = Arc::new(AtomicUsize::new(0));
    let locked = Arc::new(AtomicBool::new(false));
    let temporary_default = Arc::new(AtomicBool::new(false));
    let hang_search = Arc::new(AtomicBool::new(false));
    type HandoverHook = (mpsc::Sender<()>, mpsc::Receiver<()>);
    let handover_hook: Arc<Mutex<Option<HandoverHook>>> = Arc::new(Mutex::new(None));
    let stop_1 = Arc::new(AtomicBool::new(false));

    let (
        m1_senders,
        m1_registered,
        m1_unregistered,
        m1_unexpected,
        m1_searches,
        m1_closes,
        m1_locked,
        m1_temp,
        m1_hang,
        m1_handover,
    ) = (
        senders.clone(),
        registered_senders.clone(),
        search_before_registration.clone(),
        unexpected.clone(),
        search_calls.clone(),
        close_calls.clone(),
        locked.clone(),
        temporary_default.clone(),
        hang_search.clone(),
        handover_hook.clone(),
    );
    mock_1.start_receive(
        MatchRule::new_method_call(),
        Box::new(move |message, connection| {
            let method = message.member().unwrap().to_string();
            let sender = message.sender().unwrap().to_string();
            m1_senders.lock().unwrap().insert(sender.clone());
            let reply = match method.as_str() {
                "ReadAlias" => {
                    m1_registered.lock().unwrap().insert(sender);
                    let path = if m1_temp.load(Ordering::SeqCst) {
                        SESSION_COLLECTION
                    } else {
                        COLLECTION
                    };
                    Some(message.method_return().append1(Path::new(path).unwrap()))
                }
                "Get" => {
                    let hook = m1_handover.lock().unwrap().take();
                    if let Some((trigger, ready)) = hook {
                        trigger.send(()).unwrap();
                        ready.recv_timeout(Duration::from_secs(2)).unwrap();
                    }
                    Some(
                        message
                            .method_return()
                            .append1(Variant(m1_locked.load(Ordering::SeqCst))),
                    )
                }
                "SearchItems" => {
                    m1_searches.fetch_add(1, Ordering::SeqCst);
                    if !m1_registered.lock().unwrap().contains(&sender) {
                        m1_unregistered.fetch_add(1, Ordering::SeqCst);
                    }
                    if m1_hang.swap(false, Ordering::SeqCst) {
                        None
                    } else {
                        let item = Path::new(ITEM).unwrap();
                        Some(
                            message
                                .method_return()
                                .append2(vec![item], Vec::<Path<'static>>::new()),
                        )
                    }
                }
                "OpenSession" => {
                    if !m1_registered.lock().unwrap().contains(&sender) {
                        m1_unregistered.fetch_add(1, Ordering::SeqCst);
                    }
                    Some(
                        message
                            .method_return()
                            .append2(Variant(""), Path::new(SESSION_1).unwrap()),
                    )
                }
                "GetSecrets" => {
                    if !m1_registered.lock().unwrap().contains(&sender) {
                        m1_unregistered.fetch_add(1, Ordering::SeqCst);
                    }
                    let (paths, session): (Vec<Path<'static>>, Path<'static>) =
                        message.read2().unwrap();
                    let secrets = HashMap::from([(
                        paths[0].clone(),
                        (
                            session,
                            Vec::<u8>::new(),
                            b"mock-1-secret".to_vec(),
                            "text/plain".to_string(),
                        ),
                    )]);
                    Some(message.method_return().append1(secrets))
                }
                "Close" => {
                    m1_closes.fetch_add(1, Ordering::SeqCst);
                    Some(message.method_return())
                }
                _ => {
                    m1_unexpected.fetch_add(1, Ordering::SeqCst);
                    Some(message.method_return())
                }
            };
            if let Some(reply) = reply {
                connection.send(reply).unwrap();
            }
            true
        }),
    );
    let done_1 = stop_1.clone();
    let worker_1 = std::thread::spawn(move || {
        while !done_1.load(Ordering::SeqCst) {
            mock_1.process(Duration::from_millis(5)).unwrap();
        }
    });

    invalidate_status();
    assert_eq!(probe_session().0, KeyringState::Ready);
    invalidate_status();
    assert_eq!(probe_session().0, KeyringState::Ready);

    for _ in 0..10 {
        assert_eq!(
            crate::passive_secret::read("test-service", "test-account")
                .unwrap()
                .unwrap()
                .expose_secret(),
            "mock-1-secret"
        );
    }

    let barrier = Arc::new(Barrier::new(12));
    let threads: Vec<_> = (0..12)
        .map(|_| {
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                crate::credentials::read_account("test-service", "test-account")
                    .unwrap()
                    .unwrap()
                    .expose_secret()
                    .to_string()
            })
        })
        .collect();
    for thread in threads {
        assert_eq!(thread.join().unwrap(), "mock-1-secret");
    }

    assert_eq!(
        senders.lock().unwrap().len(),
        1,
        "successive probes and rapid concurrent reads must reuse one persistent D-Bus connection"
    );
    assert_eq!(
        search_before_registration.load(Ordering::SeqCst),
        0,
        "SearchItems/OpenSession/GetSecrets must never run before ReadAlias on a client connection"
    );
    assert_eq!(
        unexpected.load(Ordering::SeqCst),
        0,
        "passive reads must never unlock, prompt, or write"
    );
    assert_eq!(
        close_calls.load(Ordering::SeqCst),
        22,
        "every passive read must close its Secret Service session"
    );

    locked.store(true, Ordering::SeqCst);
    let searches_before = search_calls.load(Ordering::SeqCst);
    assert_eq!(
        crate::passive_secret::read("test-service", "test-account")
            .unwrap_err()
            .code,
        openless_core::BackendErrorCode::VaultLocked
    );
    assert_eq!(
        search_calls.load(Ordering::SeqCst),
        searches_before,
        "locked vault must fail before SearchItems"
    );
    assert_eq!(
        probe_session().0,
        KeyringState::Locked,
        "locked read must invalidate cached Ready status"
    );

    locked.store(false, Ordering::SeqCst);
    temporary_default.store(true, Ordering::SeqCst);
    let temp_err = crate::passive_secret::read("test-service", "test-account").unwrap_err();
    assert_eq!(temp_err.code, openless_core::BackendErrorCode::Persistence);
    assert!(temp_err.message.contains("temporary"));
    assert_eq!(
        search_calls.load(Ordering::SeqCst),
        searches_before,
        "temporary default vault must fail before SearchItems"
    );

    temporary_default.store(false, Ordering::SeqCst);
    assert_eq!(
        crate::passive_secret::read("test-service", "test-account")
            .unwrap()
            .unwrap()
            .expose_secret(),
        "mock-1-secret"
    );
    assert_eq!(
        senders.lock().unwrap().len(),
        1,
        "healthy vault errors must not churn the persistent connection"
    );

    let searches_before = search_calls.load(Ordering::SeqCst);
    let cancel_err =
        crate::passive_secret::read_until("test-service", "test-account", Instant::now())
            .unwrap_err();
    assert_eq!(
        cancel_err.code,
        openless_core::BackendErrorCode::Persistence
    );
    assert!(cancel_err.retryable);
    assert_eq!(
        search_calls.load(Ordering::SeqCst),
        searches_before,
        "expired read must skip D-Bus I/O"
    );

    hang_search.store(true, Ordering::SeqCst);
    let started = Instant::now();
    let hang_err = crate::passive_secret::read_until(
        "test-service",
        "test-account",
        Instant::now() + Duration::from_millis(250),
    )
    .unwrap_err();
    assert_eq!(hang_err.code, openless_core::BackendErrorCode::Persistence);
    assert!(hang_err.retryable);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "hung SearchItems must time out within the operation deadline"
    );
    hang_search.store(false, Ordering::SeqCst);
    assert_eq!(
        crate::passive_secret::read("test-service", "test-account")
            .unwrap()
            .unwrap()
            .expose_secret(),
        "mock-1-secret"
    );
    assert_eq!(
        senders.lock().unwrap().len(),
        2,
        "transport timeout must reset the wedged connection and reconnect cleanly"
    );
    assert_eq!(search_before_registration.load(Ordering::SeqCst), 0);

    let (trigger_tx, trigger_rx) = mpsc::channel();
    let (ready_tx, ready_rx) = mpsc::channel();
    *handover_hook.lock().unwrap() = Some((trigger_tx, ready_rx));

    let m2_senders = Arc::new(Mutex::new(HashSet::<String>::new()));
    let m2_registered = Arc::new(Mutex::new(HashSet::<String>::new()));
    let m2_read_aliases = Arc::new(AtomicUsize::new(0));
    let m2_calls = Arc::new(AtomicUsize::new(0));
    let m2_unregistered = Arc::new(AtomicUsize::new(0));
    let m2_unexpected = Arc::new(AtomicUsize::new(0));
    let stop_2 = Arc::new(AtomicBool::new(false));
    let (s2, reg2, alias2, calls2, unreg2, bad2, done_2) = (
        m2_senders.clone(),
        m2_registered.clone(),
        m2_read_aliases.clone(),
        m2_calls.clone(),
        m2_unregistered.clone(),
        m2_unexpected.clone(),
        stop_2.clone(),
    );
    let worker_2 = std::thread::spawn(move || {
        let mock_2 = Connection::new_session().unwrap();
        mock_2.start_receive(
            MatchRule::new_method_call(),
            Box::new(move |message, connection| {
                let method = message.member().unwrap().to_string();
                let sender = message.sender().unwrap().to_string();
                calls2.fetch_add(1, Ordering::SeqCst);
                s2.lock().unwrap().insert(sender.clone());
                let reply = match method.as_str() {
                    "ReadAlias" => {
                        alias2.fetch_add(1, Ordering::SeqCst);
                        reg2.lock().unwrap().insert(sender);
                        message
                            .method_return()
                            .append1(Path::new(COLLECTION).unwrap())
                    }
                    "Get" => message.method_return().append1(Variant(false)),
                    "SearchItems" => {
                        if !reg2.lock().unwrap().contains(&sender) {
                            unreg2.fetch_add(1, Ordering::SeqCst);
                        }
                        let item = Path::new(ITEM).unwrap();
                        message
                            .method_return()
                            .append2(vec![item], Vec::<Path<'static>>::new())
                    }
                    "OpenSession" => {
                        if !reg2.lock().unwrap().contains(&sender) {
                            unreg2.fetch_add(1, Ordering::SeqCst);
                        }
                        message
                            .method_return()
                            .append2(Variant(""), Path::new(SESSION_2).unwrap())
                    }
                    "GetSecrets" => {
                        if !reg2.lock().unwrap().contains(&sender) {
                            unreg2.fetch_add(1, Ordering::SeqCst);
                        }
                        let (paths, session): (Vec<Path<'static>>, Path<'static>) =
                            message.read2().unwrap();
                        let secrets = HashMap::from([(
                            paths[0].clone(),
                            (
                                session,
                                Vec::<u8>::new(),
                                b"mock-2-secret".to_vec(),
                                "text/plain".to_string(),
                            ),
                        )]);
                        message.method_return().append1(secrets)
                    }
                    "Close" => message.method_return(),
                    _ => {
                        bad2.fetch_add(1, Ordering::SeqCst);
                        message.method_return()
                    }
                };
                connection.send(reply).unwrap();
                true
            }),
        );
        if trigger_rx.recv().is_ok() {
            assert_eq!(
                mock_2
                    .request_name("org.freedesktop.secrets", false, true, false)
                    .unwrap(),
                RequestNameReply::PrimaryOwner
            );
            ready_tx.send(()).unwrap();
            while !done_2.load(Ordering::SeqCst) {
                mock_2.process(Duration::from_millis(5)).unwrap();
            }
        }
    });

    assert_eq!(
        crate::passive_secret::read("test-service", "test-account")
            .unwrap()
            .unwrap()
            .expose_secret(),
        "mock-1-secret",
        "in-flight read must remain pinned to the owner whose vault was verified"
    );
    assert_eq!(
        m2_calls.load(Ordering::SeqCst),
        0,
        "new owner must not receive mid-read SearchItems from an earlier vault check"
    );

    assert_eq!(
        crate::passive_secret::read("test-service", "test-account")
            .unwrap()
            .unwrap()
            .expose_secret(),
        "mock-2-secret",
        "next read must resolve and read cleanly from the new owner"
    );
    assert_eq!(m2_read_aliases.load(Ordering::SeqCst), 1);
    assert_eq!(m2_unregistered.load(Ordering::SeqCst), 0);
    assert_eq!(m2_unexpected.load(Ordering::SeqCst), 0);
    assert_eq!(m2_senders.lock().unwrap().len(), 1);
    let m2_sender = m2_senders.lock().unwrap().iter().next().unwrap().clone();
    assert!(
        senders.lock().unwrap().contains(&m2_sender),
        "switching to a new Secret Service owner must reuse the existing client connection"
    );
    assert_eq!(unexpected.load(Ordering::SeqCst), 0);

    stop_2.store(true, Ordering::SeqCst);
    worker_2.join().unwrap();
    stop_1.store(true, Ordering::SeqCst);
    worker_1.join().unwrap();
}

#[test]
fn unlock_stalled_handshake_is_bounded_cancellable_and_releases_active() {
    use std::os::unix::net::UnixListener;
    let temp = tempfile::tempdir().unwrap();
    let socket = temp.path().join("stalled.sock");
    let _listener = UnixListener::bind(&socket).unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child
        .args([
            "--exact",
            "linux_access::unlock_tests::stalled_handshake_unlock_child",
            "--nocapture",
        ])
        .env("OPENLESS_STALLED_UNLOCK_TEST", "1")
        .env("XDG_RUNTIME_DIR", temp.path())
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}", socket.display()),
        );
    let result = openless_linux_native::process::bounded_probe_output(
        &mut child,
        Duration::from_secs(10),
        65536,
    )
    .expect("stalled handshake unlock test timed out");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
}

#[test]
fn stalled_handshake_unlock_child() {
    if std::env::var("OPENLESS_STALLED_UNLOCK_TEST").as_deref() != Ok("1") {
        return;
    }
    let start = Instant::now();
    let first = unlock_default_vault(Duration::from_millis(80)).unwrap_err();
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "stalled bus handshake must obey unlock timeout"
    );
    assert_eq!(first.code, openless_core::BackendErrorCode::Persistence);

    let second = unlock_default_vault(Duration::from_millis(80)).unwrap_err();
    assert_eq!(
        second.code,
        openless_core::BackendErrorCode::Persistence,
        "timed out handshake must release ACTIVE instead of returning Busy"
    );

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let task = tokio::spawn(unlock_default_vault_async(Duration::from_secs(30)));
        tokio::time::sleep(Duration::from_millis(40)).await;
        task.abort();
        let _ = task.await;
    });

    let wait_deadline = Instant::now() + Duration::from_secs(1);
    loop {
        let err = unlock_default_vault(Duration::from_millis(40)).unwrap_err();
        if err.code != openless_core::BackendErrorCode::Busy {
            assert_eq!(err.code, openless_core::BackendErrorCode::Persistence);
            break;
        }
        assert!(
            Instant::now() < wait_deadline,
            "cancelled handshake must release ACTIVE promptly"
        );
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[test]
fn unlock_respects_remaining_deadline_and_exits_on_owner_exit() {
    private_service_bus(
        "linux_access::unlock_tests::unlock_deadline_and_owner_exit_child",
        false,
    );
}

#[test]
fn unlock_deadline_and_owner_exit_child() {
    if std::env::var("OPENLESS_UNLOCK_DEADLINE_TEST").as_deref() != Ok("1") {
        return;
    }
    use std::sync::Mutex;

    const COLLECTION: &str = "/org/freedesktop/secrets/collection/test";
    const PROMPT: &str = "/org/freedesktop/secrets/prompt/test";

    let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap();
    let mock = Connection::new_address(&address).unwrap();
    mock.request_name("org.freedesktop.secrets", false, true, false)
        .unwrap();
    let hang_method: Arc<Mutex<Option<&'static str>>> = Arc::new(Mutex::new(None));
    let hang_dismiss = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    let hm = hang_method.clone();
    let hd = hang_dismiss.clone();
    mock.start_receive(
        MatchRule::new_method_call(),
        Box::new(move |message, connection| {
            let method = message.member().unwrap().to_string();
            if *hm.lock().unwrap() == Some(method.as_str()) {
                return true;
            }
            if method == "Dismiss" && hd.load(Ordering::SeqCst) {
                return true;
            }
            let reply = match method.as_str() {
                "ReadAlias" => message
                    .method_return()
                    .append1(Path::new(COLLECTION).unwrap()),
                "Get" => message.method_return().append1(Variant(true)),
                "Unlock" => message
                    .method_return()
                    .append2(Vec::<Path<'static>>::new(), Path::new(PROMPT).unwrap()),
                "Prompt" | "Dismiss" => message.method_return(),
                other => panic!("Unexpected wallet operation: {other}"),
            };
            let _ = connection.send(reply);
            true
        }),
    );
    let done = stop.clone();
    let worker = std::thread::spawn(move || {
        while !done.load(Ordering::SeqCst) {
            if mock.process(Duration::from_millis(5)).is_err() {
                break;
            }
        }
    });

    for method in ["ReadAlias", "Unlock", "Prompt"] {
        *hang_method.lock().unwrap() = Some(method);
        hang_dismiss.store(method == "Prompt", Ordering::SeqCst);
        let start = Instant::now();
        let err = unlock_default_vault(Duration::from_millis(120)).unwrap_err();
        let elapsed = start.elapsed();
        assert_eq!(err.code, openless_core::BackendErrorCode::Persistence);
        assert!(
            elapsed < Duration::from_secs(1),
            "hung {method} exceeded remaining deadline ({elapsed:?})"
        );
    }

    stop.store(true, Ordering::SeqCst);
    worker.join().unwrap();

    // Owner disconnects while unlock is waiting for Prompt.Completed.
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let owner_thread = std::thread::spawn(move || {
        let conn = Connection::new_address(&address).unwrap();
        conn.request_name("org.freedesktop.secrets", false, true, false)
            .unwrap();
        let drop_now = Arc::new(AtomicBool::new(false));
        let trigger = drop_now.clone();
        conn.start_receive(
            MatchRule::new_method_call(),
            Box::new(move |message, connection| {
                let method = message.member().unwrap().to_string();
                let reply = match method.as_str() {
                    "ReadAlias" => message
                        .method_return()
                        .append1(Path::new(COLLECTION).unwrap()),
                    "Get" => message.method_return().append1(Variant(true)),
                    "Unlock" => message
                        .method_return()
                        .append2(Vec::<Path<'static>>::new(), Path::new(PROMPT).unwrap()),
                    "Prompt" => {
                        trigger.store(true, Ordering::SeqCst);
                        message.method_return()
                    }
                    "Dismiss" => message.method_return(),
                    other => panic!("Unexpected wallet operation: {other}"),
                };
                let _ = connection.send(reply);
                connection.channel().flush();
                true
            }),
        );
        ready_tx.send(()).unwrap();
        while !drop_now.load(Ordering::SeqCst) {
            if conn.process(Duration::from_millis(5)).is_err() {
                break;
            }
        }
        // Dropping `conn` closes the Secret Service owner while the bus stays up.
    });
    ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();

    let start = Instant::now();
    let err = unlock_default_vault(Duration::from_secs(30)).unwrap_err();
    assert_eq!(err.code, openless_core::BackendErrorCode::Persistence);
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "owner disconnect during prompt must exit immediately instead of waiting for full timeout"
    );
    owner_thread.join().unwrap();

    let follow_up = unlock_default_vault(Duration::from_millis(50)).unwrap_err();
    assert_ne!(follow_up.code, openless_core::BackendErrorCode::Busy);
}

#[test]
fn unlock_exits_immediately_on_session_bus_disconnect() {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    let temp = tempfile::tempdir().unwrap();
    let bus_socket = temp.path().join("bus");
    let config = temp.path().join("bus.conf");
    std::fs::write(
        &config,
        format!(
            "<busconfig><type>session</type><listen>unix:path={}</listen><auth>EXTERNAL</auth><policy context=\"default\"><allow send_destination=\"*\"/><allow receive_sender=\"*\"/><allow own=\"*\"/></policy></busconfig>",
            bus_socket.display()
        ),
    )
    .unwrap();
    let mut daemon = Command::new("dbus-daemon")
        .arg("--nofork")
        .arg("--print-address=1")
        .arg(format!("--config-file={}", config.display()))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut address = String::new();
    BufReader::new(daemon.stdout.take().unwrap())
        .read_line(&mut address)
        .unwrap();

    let marker = temp.path().join("prompt-shown");
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "linux_access::unlock_tests::unlock_bus_disconnect_child",
            "--nocapture",
        ])
        .env("OPENLESS_UNLOCK_BUS_DISCONNECT_TEST", "1")
        .env("OPENLESS_UNLOCK_DISCONNECT_MARKER", &marker)
        .env("XDG_RUNTIME_DIR", temp.path())
        .env("DBUS_SESSION_BUS_ADDRESS", address.trim())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let marker_deadline = Instant::now() + Duration::from_secs(5);
    while !marker.exists() {
        if let Some(status) = child.try_wait().unwrap() {
            let _ = daemon.kill();
            let _ = daemon.wait();
            panic!("disconnect child exited before Prompt was shown: {status}");
        }
        if Instant::now() >= marker_deadline {
            let _ = child.kill();
            let _ = child.wait();
            let _ = daemon.kill();
            let _ = daemon.wait();
            panic!("timed out waiting for Prompt before killing bus daemon");
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    // Give the child a brief moment to receive Prompt's reply and enter the wait loop.
    std::thread::sleep(Duration::from_millis(40));
    let _ = daemon.kill();
    let _ = daemon.wait();

    let exit_deadline = Instant::now() + Duration::from_secs(6);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= exit_deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("unlock_cancellable did not exit promptly after session bus disconnect");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let output = child.wait_with_output().unwrap();
    assert!(
        status.success(),
        "bus disconnect child failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn unlock_bus_disconnect_child() {
    if std::env::var("OPENLESS_UNLOCK_BUS_DISCONNECT_TEST").as_deref() != Ok("1") {
        return;
    }
    const COLLECTION: &str = "/org/freedesktop/secrets/collection/test";
    const PROMPT: &str = "/org/freedesktop/secrets/prompt/test";

    let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap();
    let marker = std::env::var("OPENLESS_UNLOCK_DISCONNECT_MARKER").unwrap();
    let mock = Connection::new_address(&address).unwrap();
    mock.request_name("org.freedesktop.secrets", false, true, false)
        .unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    mock.start_receive(
        MatchRule::new_method_call(),
        Box::new(move |message, connection| {
            let method = message.member().unwrap().to_string();
            let reply = match method.as_str() {
                "ReadAlias" => message
                    .method_return()
                    .append1(Path::new(COLLECTION).unwrap()),
                "Get" => message.method_return().append1(Variant(true)),
                "Unlock" => message
                    .method_return()
                    .append2(Vec::<Path<'static>>::new(), Path::new(PROMPT).unwrap()),
                "Prompt" => {
                    let reply = message.method_return();
                    let _ = connection.send(reply);
                    connection.channel().flush();
                    let _ = std::fs::write(&marker, b"shown");
                    return true;
                }
                "Dismiss" => message.method_return(),
                other => panic!("Unexpected wallet operation: {other}"),
            };
            let _ = connection.send(reply);
            true
        }),
    );
    let done = stop.clone();
    let worker = std::thread::spawn(move || {
        while !done.load(Ordering::SeqCst) {
            if mock.process(Duration::from_millis(5)).is_err() {
                break;
            }
        }
    });

    let start = Instant::now();
    let err = unlock_default_vault(Duration::from_secs(30)).unwrap_err();
    assert_eq!(err.code, openless_core::BackendErrorCode::Persistence);
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "session bus disconnect must exit immediately instead of spinning until timeout"
    );

    let follow_up = unlock_default_vault(Duration::from_millis(50)).unwrap_err();
    assert_ne!(follow_up.code, openless_core::BackendErrorCode::Busy);

    stop.store(true, Ordering::SeqCst);
    let _ = worker.join();
}

fn assert_sync_wallet_denied(directory: &std::path::Path) {
    use openless_core::{credentials::SyncSecretAccount, CredentialStore, SecretValue};
    let store = crate::LinuxCredentialStore::open(directory).unwrap();
    let journal = format!("cloud-sync.e2ee.local.{}", "a".repeat(64));
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(async {
            for name in [
                "sync.device_seed",
                "sync.dav_password",
                "sync.session_token",
                &journal,
            ] {
                let key = SyncSecretAccount::new(name).unwrap();
                for error in [
                    store.read_sync_secret(key.clone()).await.unwrap_err(),
                    store
                        .write_sync_secret(key.clone(), SecretValue::new("fixture"))
                        .await
                        .unwrap_err(),
                    store.remove_sync_secret(key).await.unwrap_err(),
                ] {
                    assert_eq!(
                        error.code,
                        openless_core::BackendErrorCode::PermissionDenied
                    );
                    assert_eq!(error.details.unwrap()["reason"], "secure_storage_denied");
                }
            }
            let identity_dir = tempfile::tempdir().unwrap();
            std::fs::write(identity_dir.path().join("credential-backend"), "keyring\n").unwrap();
            let identity = crate::LinuxCredentialStore::open(identity_dir.path()).unwrap();
            let key = openless_core::CredentialKey::new(
                openless_core::CredentialNamespace::Marketplace,
                None,
                openless_core::MARKETPLACE_GITHUB_TOKEN_ACCOUNT,
            )
            .unwrap();
            let error = identity
                .write(key, SecretValue::new("fixture-github"))
                .await
                .unwrap_err();
            assert_eq!(error.message, "secure_storage_denied");
            assert!(!identity_dir.path().join("credentials.encrypted").exists());
            let metadata =
                std::fs::read_to_string(identity_dir.path().join("credential-metadata.json"))
                    .unwrap();
            assert!(!metadata.contains("fixture-github"));
        });
    assert!(!directory.join("credentials.encrypted").exists());
    assert!(!directory.join("credential-metadata.json").exists());
}
