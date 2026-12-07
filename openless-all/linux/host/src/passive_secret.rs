//! Secret Service reads that never call Unlock, Prompt or CreateCollection.
//! Keep keyring-compatible attributes, but avoid keyring's implicit unlock path.
use dbus::arg::Variant;
use dbus::blocking::Connection;
use dbus::Path;
use openless_core::{BackendError, BackendErrorCode, SecretValue};
use std::collections::HashMap;
use std::time::Duration;

fn unavailable(_: dbus::Error) -> BackendError {
    BackendError::new(BackendErrorCode::Persistence,
        "Secret Service read failed or timed out; no unlock was requested and saved credentials were not changed").retryable(true)
}

pub(crate) fn read(service: &str, account: &str) -> Result<Option<SecretValue>, BackendError> {
    crate::linux_access::ensure_persistent_vault()?;
    let connection = Connection::new_session().map_err(unavailable)?;
    let bus = connection.with_proxy(
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        Duration::from_secs(1),
    );
    let (owner,): (String,) = bus
        .method_call(
            "org.freedesktop.DBus",
            "GetNameOwner",
            ("org.freedesktop.secrets",),
        )
        .map_err(unavailable)?;
    let proxy = connection.with_proxy(
        owner.as_str(),
        "/org/freedesktop/secrets",
        Duration::from_secs(1),
    );
    let attributes = HashMap::from([("service", service), ("username", account)]);
    let (unlocked, locked): (Vec<Path<'static>>, Vec<Path<'static>>) = proxy
        .method_call(
            "org.freedesktop.Secret.Service",
            "SearchItems",
            (attributes,),
        )
        .map_err(unavailable)?;
    if !locked.is_empty() {
        return Err(crate::linux_access::vault_locked_error());
    }
    if unlocked.is_empty() {
        return Ok(None);
    }
    if unlocked.len() != 1 {
        return Err(BackendError::new(
            BackendErrorCode::Persistence,
            "Multiple matching credentials exist; refusing to choose or unlock another wallet",
        ));
    }
    // 'plain' is the standard local Secret Service session algorithm, not a
    // plaintext disk fallback. The user's authenticated session bus carries it.
    let (_, session): (Variant<Box<dyn dbus::arg::RefArg>>, Path<'static>) = proxy
        .method_call(
            "org.freedesktop.Secret.Service",
            "OpenSession",
            ("plain", Variant("")),
        )
        .map_err(unavailable)?;
    struct Session<'a> {
        connection: &'a Connection,
        owner: &'a str,
        path: Path<'static>,
    }
    impl Drop for Session<'_> {
        fn drop(&mut self) {
            let _: Result<(), _> = self
                .connection
                .with_proxy(self.owner, self.path.clone(), Duration::from_secs(1))
                .method_call("org.freedesktop.Secret.Session", "Close", ());
        }
    }
    let _session = Session {
        connection: &connection,
        owner: &owner,
        path: session.clone(),
    };
    type Secret = (Path<'static>, Vec<u8>, Vec<u8>, String);
    let (mut secrets,): (HashMap<Path<'static>, Secret>,) = proxy
        .method_call(
            "org.freedesktop.Secret.Service",
            "GetSecrets",
            (unlocked.clone(), session.clone()),
        )
        .map_err(unavailable)?;
    let (returned_session, parameters, bytes, _) = secrets
        .remove(&unlocked[0])
        .ok_or_else(crate::linux_access::vault_locked_error)?;
    if returned_session != session || !parameters.is_empty() {
        return Err(BackendError::new(
            BackendErrorCode::Persistence,
            "Invalid Secret Service session response",
        ));
    }
    let value = String::from_utf8(bytes).map_err(|_| {
        BackendError::new(
            BackendErrorCode::Persistence,
            "Credential is not valid UTF-8",
        )
    })?;
    Ok(Some(SecretValue::new(value)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use dbus::{channel::MatchingReceiver, channel::Sender, message::MatchRule};
    use std::sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    };

    #[test]
    fn reads_never_request_unlock_on_private_bus() {
        let status = std::process::Command::new("dbus-run-session")
            .arg("--")
            .arg(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "passive_secret::tests::private_bus_child",
                "--nocapture",
            ])
            .env("OPENLESS_PASSIVE_SECRET_TEST", "1")
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[test]
    fn private_bus_child() {
        if std::env::var("OPENLESS_PASSIVE_SECRET_TEST").as_deref() != Ok("1") {
            return;
        }
        let mock = Connection::new_session().unwrap();
        mock.request_name("org.freedesktop.secrets", false, true, false)
            .unwrap();
        let phase = Arc::new(AtomicUsize::new(0));
        let unexpected = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (p, bad) = (phase.clone(), unexpected.clone());
        mock.start_receive(
            MatchRule::new_method_call(),
            Box::new(move |message, connection| {
                let method = message.member().unwrap().to_string();
                let phase = p.load(Ordering::SeqCst);
                let reply = match method.as_str() {
                    "ReadAlias" => message
                        .method_return()
                        .append1(Path::new("/org/freedesktop/secrets/collection/test").unwrap()),
                    "Get" => message.method_return().append1(Variant(phase == 0)),
                    "SearchItems" => {
                        let item =
                            Path::new("/org/freedesktop/secrets/collection/test/item").unwrap();
                        message.method_return().append2(
                            if phase == 1 {
                                vec![]
                            } else {
                                vec![item.clone()]
                            },
                            if phase == 1 { vec![item] } else { vec![] },
                        )
                    }
                    "OpenSession" => message.method_return().append2(
                        Variant(""),
                        Path::new("/org/freedesktop/secrets/session/test").unwrap(),
                    ),
                    "GetSecrets" => {
                        let (paths, session): (Vec<Path<'static>>, Path<'static>) =
                            message.read2().unwrap();
                        let secrets = if phase == 3 {
                            HashMap::new()
                        } else {
                            HashMap::from([(
                                paths[0].clone(),
                                (
                                    session,
                                    Vec::<u8>::new(),
                                    b"private-test-value".to_vec(),
                                    "text/plain".to_string(),
                                ),
                            )])
                        };
                        message.method_return().append1(secrets)
                    }
                    "Close" => message.method_return(),
                    _ => {
                        bad.fetch_add(1, Ordering::SeqCst);
                        message.method_return()
                    }
                };
                connection.send(reply).unwrap();
                true
            }),
        );
        let done = stop.clone();
        let worker = std::thread::spawn(move || {
            while !done.load(Ordering::SeqCst) {
                mock.process(Duration::from_millis(20)).unwrap();
            }
        });
        assert!(
            read("test-service", "test-account").is_err(),
            "locked collection must fail without prompting"
        );
        phase.store(1, Ordering::SeqCst);
        assert!(
            read("test-service", "test-account").is_err(),
            "locked item must not be unlocked implicitly"
        );
        phase.store(2, Ordering::SeqCst);
        assert_eq!(
            read("test-service", "test-account")
                .unwrap()
                .unwrap()
                .expose_secret(),
            "private-test-value"
        );
        phase.store(3, Ordering::SeqCst);
        assert!(
            read("test-service", "test-account").is_err(),
            "locking between search and GetSecrets must fail, not prompt"
        );
        assert_eq!(
            unexpected.load(Ordering::SeqCst),
            0,
            "no Unlock, Prompt, create, or write calls are permitted"
        );
        stop.store(true, Ordering::SeqCst);
        worker.join().unwrap();
    }
}
