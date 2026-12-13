//! Native QA runs under dbus-run-session + Xvfb, outside a logind session.
//! Use two private connections on the QA bus, without claiming a well-known
//! name or redirecting any other system-bus client in the host process.
use super::{observe, AtomicBool, Ordering, SessionEvent, SyncConnection};
use dbus::channel::{MatchingReceiver, Sender};
use std::{path::PathBuf, sync::Arc, time::Duration};

pub fn isolated_desktop() -> bool {
    let Some(root) = std::env::var_os("OPENLESS_DATA_DIR").map(PathBuf::from) else {
        return false;
    };
    openless_core::qa_harness::is_enabled()
        && std::env::var("OPENLESS_DESKTOP_UI").as_deref() == Ok("egui")
        && std::env::var("OPENLESS_QT_DESKTOP_CONTROL").as_deref() == Ok("1")
        && root.is_absolute()
        && std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) == Some(root.join("config"))
}

pub(super) fn watch(
    notify: impl FnMut(SessionEvent),
    stop: Arc<AtomicBool>,
) -> Result<(), dbus::Error> {
    let address = std::env::var("DBUS_SESSION_BUS_ADDRESS")
        .map_err(|_| dbus::Error::new_failed("Native QA requires dbus-run-session"))?;
    let client = SyncConnection::new_address(&address)?;
    let fixture = SyncConnection::new_address(&address)?;
    let owner = fixture.unique_name().to_string();
    let observer = client.unique_name().to_string();
    fixture.start_receive(
        dbus::message::MatchRule::new_method_call().with_sender(observer),
        Box::new(move |message, connection| {
            let member = message.member().map(|name| name.to_string());
            let unsupported = || {
                message.error(
                    &dbus::strings::ErrorName::new("org.freedesktop.DBus.Error.NotSupported")
                        .unwrap(),
                    &std::ffi::CString::new("Unsupported QA login1 request").unwrap(),
                )
            };
            let response = match member.as_deref() {
                Some("GetSessionByPID")
                    if message.read1::<u32>().ok() == Some(std::process::id()) =>
                {
                    message
                        .method_return()
                        .append1(dbus::Path::new("/org/freedesktop/login1/session/qa").unwrap())
                }
                Some("Get") => {
                    let property = message.read2::<String, String>().ok().map(|(_, name)| name);
                    match property.as_deref() {
                        Some("User") => message.method_return().append1(dbus::arg::Variant((
                            unsafe { libc::geteuid() },
                            dbus::Path::new("/org/freedesktop/login1/user/qa").unwrap(),
                        ))),
                        Some("Active") => message.method_return().append1(dbus::arg::Variant(true)),
                        Some("LockedHint" | "PreparingForSleep") => {
                            message.method_return().append1(dbus::arg::Variant(false))
                        }
                        Some("InhibitDelayMaxUSec") => message
                            .method_return()
                            .append1(dbus::arg::Variant(500_000u64)),
                        _ => unsupported(),
                    }
                }
                _ => unsupported(),
            };
            let _ = connection.send(response);
            true
        }),
    );
    let finished = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let done = &finished;
        std::thread::Builder::new()
            .name("openless-qa-login1".into())
            .spawn_scoped(scope, move || {
                while !done.load(Ordering::Acquire) {
                    if fixture.process(Duration::from_millis(100)).is_err() {
                        break;
                    }
                }
            })
            .map_err(|_| dbus::Error::new_failed("Could not start QA login1"))?;
        let result = observe(client, &owner, notify, stop, true);
        finished.store(true, Ordering::Release);
        result
    })
}
