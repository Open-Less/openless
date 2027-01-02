use dbus::{
    Message,
    arg::{PropMap, RefArg, Variant},
    blocking::Connection,
    channel::{MatchingReceiver, Sender},
    message::MatchRule,
};
use openless_lifecycle_contract::{CliIntent, PlatformError, TrayState};
use openless_os_common::tray_status;
use std::{
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

const SNI: &str = "org.kde.StatusNotifierItem";
const PATH: &str = "/StatusNotifierItem";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
static TRAY: Mutex<Option<mpsc::Sender<TrayState>>> = Mutex::new(None);
fn properties(state: TrayState) -> PropMap {
    let mut props = PropMap::new();
    let mut set = |name: &str, value: Box<dyn RefArg + Send + Sync>| {
        props.insert(name.into(), Variant(value));
    };
    set("Id", Box::new("openless".to_owned()));
    set("Category", Box::new("ApplicationStatus".to_owned()));
    set("Title", Box::new(tray_status(state).to_owned()));
    set(
        "Status",
        Box::new(if state == TrayState::NeedsAttention {
            "NeedsAttention".to_owned()
        } else {
            "Active".to_owned()
        }),
    );
    set("IconName", Box::new("openless".to_owned()));
    set("ItemIsMenu", Box::new(false));
    set("Menu", Box::new(dbus::Path::from("/NO_DBUSMENU")));
    props
}
pub(super) fn update(initial: TrayState) -> Result<(), PlatformError> {
    let mut owner = TRAY.lock().unwrap();
    if owner.as_ref().is_some_and(|tx| tx.send(initial).is_ok()) {
        return Ok(());
    }
    let bus = Connection::new_session().map_err(|_| PlatformError::Unavailable)?;
    let current = Arc::new(Mutex::new(initial));
    let value = current.clone();
    bus.start_receive(
        MatchRule::new_method_call(),
        Box::new(move |method, connection| {
            if method.path().is_none_or(|path| &*path != PATH) {
                return true;
            }
            let mut props = properties(*value.lock().unwrap());
            let reply = match method.member().as_deref() {
                Some("GetAll") => method.method_return().append1(props),
                Some("Get") => {
                    let Ok((_, key)) = method.read2::<String, String>() else {
                        return true;
                    };
                    let Some(prop) = props.remove(&key) else {
                        return true;
                    };
                    method.method_return().append1(prop)
                }
                Some("Activate" | "SecondaryActivate" | "ContextMenu") => {
                    let intent = if method.member().is_some_and(|name| &*name == "Activate") {
                        CliIntent::ShowMain
                    } else {
                        CliIntent::OpenSettings
                    };
                    let _ = super::shell().trigger(intent);
                    method.method_return()
                }
                _ => return true,
            };
            let _ = connection.send(reply);
            true
        }),
    );
    let _: () = bus
        .with_proxy(WATCHER, "/StatusNotifierWatcher", Duration::from_secs(1))
        .method_call(WATCHER, "RegisterStatusNotifierItem", (PATH,))
        .map_err(|_| PlatformError::Unavailable)?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        loop {
            match rx.try_recv() {
                Ok(next) => {
                    *current.lock().unwrap() = next;
                    let _ = bus.send(Message::new_signal(PATH, SNI, "NewTitle").unwrap());
                    let _ = bus.send(
                        Message::new_signal(PATH, SNI, "NewStatus")
                            .unwrap()
                            .append1(if next == TrayState::NeedsAttention {
                                "NeedsAttention"
                            } else {
                                "Active"
                            }),
                    );
                }
                Err(mpsc::TryRecvError::Disconnected) => break,
                Err(mpsc::TryRecvError::Empty) => {}
            }
            if bus.process(Duration::from_millis(100)).is_err() {
                break;
            }
        }
    });
    *owner = Some(tx);
    Ok(())
}
