//! Exercise the real Secret.Service.Unlock(ao) and Prompt protocol on a private
//! session bus. No access to the developer's wallet and no interactive dialogs.
use super::*;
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
    private_service_bus("linux_access::unlock_tests::activatable_service_child", true);
}
fn private_service_bus(test: &str, activatable: bool) {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    let directory = tempfile::tempdir().unwrap();
    if activatable {
        std::fs::write(directory.path().join("org.freedesktop.secrets.service"), "[D-BUS Service]\nName=org.freedesktop.secrets\nExec=/bin/false\n").unwrap();
    }
    let config = directory.path().join("bus.conf");
    std::fs::write(&config, format!("<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen><auth>EXTERNAL</auth><servicedir>{}</servicedir><policy context=\"default\"><allow send_destination=\"*\"/><allow receive_sender=\"*\"/><allow own=\"*\"/></policy></busconfig>", directory.path().display())).unwrap();
    let mut daemon = Command::new("dbus-daemon").arg("--nofork").arg("--print-address=1").arg(format!("--config-file={}", config.display())).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut address = String::new();
    BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut address).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap());
    child.args(["--exact", test, "--nocapture"]).env("OPENLESS_UNLOCK_PROTOCOL_TEST", "1").env("OPENLESS_ACTIVATABLE_TEST", "1").env("DBUS_SESSION_BUS_ADDRESS", address.trim());
    let result = crate::active_window::bounded_probe_output(&mut child, Duration::from_secs(12), 65536);
    let _ = daemon.kill(); let _ = daemon.wait();
    let result = result.expect("activation fixture timed out");
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stdout));
}
#[test]
fn activatable_service_child() {
    if std::env::var("OPENLESS_ACTIVATABLE_TEST").as_deref() != Ok("1") { return; }
    assert!(!secret_service_absent().unwrap(), "activatable wallet is not absent");
    let directory = tempfile::tempdir().unwrap();
    let backend = crate::secret_backend::SecretBackend::open_with_tool(directory.path(), std::path::Path::new("/bin/false"));
    assert!(backend.read("test", "key").is_err());
    assert_eq!(std::fs::read_to_string(directory.path().join("credential-backend")).unwrap(), "keyring\n");
    assert!(!directory.path().join("credentials.encrypted").exists());
    let connection = Connection::new_session().unwrap();
    let result: Result<(String,), _> = connection.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", Duration::from_secs(1)).method_call("org.freedesktop.DBus", "GetNameOwner", ("org.freedesktop.secrets",));
    assert_eq!(result.unwrap_err().name(), Some("org.freedesktop.DBus.Error.NameHasNoOwner"), "passive probe must not start the service");
}
#[test]
fn bus_connection_failure_is_not_service_absence() {
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "linux_access::unlock_tests::broken_bus_child", "--nocapture"])
        .env("OPENLESS_BROKEN_BUS_TEST", "1")
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/openless-test-bus")
        .status().unwrap();
    assert!(result.success());
}
#[test]
fn broken_bus_child() {
    if std::env::var("OPENLESS_BROKEN_BUS_TEST").as_deref() != Ok("1") { return; }
    assert!(secret_service_absent().is_err());
    let directory = tempfile::tempdir().unwrap();
    let backend = crate::secret_backend::SecretBackend::open(directory.path());
    assert!(backend.read("test", "key").is_err());
    assert!(!directory.path().join("credential-backend").exists());
    std::fs::write(directory.path().join("credential-backend"), "keyring\n").unwrap();
    let restarted = crate::secret_backend::SecretBackend::open(directory.path());
    assert!(restarted.read("test", "key").is_err());
    assert!(restarted.write("test", "key", None).is_err());
    assert_eq!(std::fs::read_to_string(directory.path().join("credential-backend")).unwrap(), "keyring\n");
}
#[test]
fn private_bus_child() {
    if std::env::var("OPENLESS_UNLOCK_PROTOCOL_TEST").as_deref() != Ok("1") {
        return;
    }
    assert!(secret_service_absent().unwrap());
    let delayed_directory = tempfile::tempdir().unwrap();
    let delayed = crate::secret_backend::SecretBackend::open_with_tool(delayed_directory.path(), std::path::Path::new("/bin/false"));
    assert!(delayed.read("test", "key").is_err());
    assert!(!delayed_directory.path().join("credential-backend").exists(), "failed machine encryption must not pin a new store");
    // A persisted Keyring identity is not permission to use the machine store
    // when the service temporarily has no owner, including E2EE recovery and
    // deletion (which must not falsely report success against an empty store).
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("credential-backend"), "keyring\n").unwrap();
    let backend = crate::secret_backend::SecretBackend::open(directory.path());
    let wrapping = openless_core::credentials::SyncSecretAccount::new(format!("cloud-sync.e2ee.local.{}", "b".repeat(64))).unwrap();
    for account in ["provider", wrapping.as_str()] {
        assert!(backend.read(crate::credentials::KEYRING_SERVICE, account).is_err());
        assert!(backend.write(crate::credentials::KEYRING_SERVICE, account, None).is_err());
    }
    assert!(!directory.path().join("credentials.encrypted").exists());
    assert_eq!(std::fs::read_to_string(directory.path().join("credential-backend")).unwrap(), "keyring\n");
    // A service may also appear while a *successful* machine-encryption
    // preflight is in flight. Its late owner must win before binding is durable.
    let racing_directory = tempfile::tempdir().unwrap();
    let helper = racing_directory.path().join("probe-fixture");
    std::fs::write(&helper, r#"#!/bin/sh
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
"#).unwrap();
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
        connection.request_name("org.freedesktop.secrets", false, true, false).unwrap();
        std::fs::write(root.join("owner-ready"), b"ready").unwrap();
        hold.recv_timeout(Duration::from_secs(4)).unwrap();
    });
    let racing = crate::secret_backend::SecretBackend::open_with_tool(racing_directory.path(), &helper);
    assert!(racing.read("test", "key").is_err()); // late owner is not yet serving its wallet
    assert_eq!(std::fs::read_to_string(racing_directory.path().join("credential-backend")).unwrap(), "keyring\n");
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
                    // Assert the standard signature, and pin unlock to the default
                    // persistent collection rather than all wallets or arbitrary items.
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
    assert!(delayed.read("test", "key").is_err(), "late service is locked, not absent");
    assert_eq!(std::fs::read_to_string(delayed_directory.path().join("credential-backend")).unwrap(), "keyring\n");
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
        // A current-thread runtime must keep ticking while Unlock awaits a user.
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
