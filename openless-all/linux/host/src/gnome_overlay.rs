//! The GNOME Shell extension that keeps the recording capsule on top without focusing it.
//!
//! GNOME has no layer-shell. The extension (`linux/gnome-shell`) ships with the packages and
//! stays off until the user turns it on. It owns `BUS_NAME` while it runs.
use dbus::{arg::PropMap, blocking::Connection, message::MatchRule, Message};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const UUID: &str = "openless@openless.top";
const BUS_NAME: &str = "top.openless.GnomeOverlay";
/// `Meta.Window.set_type` is public from this version on.
const OLDEST_SHELL: u32 = 49;
const TIMEOUT: Duration = Duration::from_secs(2);

/// Reports whether the extension is running, now and on every later change.
pub fn watch(changed: impl Fn(bool) + Send + 'static) {
    if !on_gnome() {
        return;
    }
    let run = move || -> Result<(), dbus::Error> {
        let bus = Connection::new_session()?;
        let mut rule = MatchRule::new_signal("org.freedesktop.DBus", "NameOwnerChanged");
        rule.sender = Some("org.freedesktop.DBus".into());
        let (send, receive) = std::sync::mpsc::channel();
        bus.add_match(
            rule,
            move |(name, _, owner): (String, String, String), _, _| {
                if name == BUS_NAME {
                    let _ = send.send(!owner.is_empty());
                }
                true
            },
        )?;
        changed(running(&bus));
        loop {
            bus.process(Duration::from_secs(3600))?;
            receive.try_iter().for_each(&changed);
        }
    };
    let _ = std::thread::Builder::new()
        .name("openless-gnome-overlay".into())
        .spawn(move || {
            if let Err(error) = run() {
                log::warn!("[linux] GNOME overlay watch stopped: {error}");
            }
        });
}

/// `null` outside GNOME on Wayland, where the capsule needs no extension.
pub fn status() -> Value {
    if !on_gnome() {
        return Value::Null;
    }
    let Ok(bus) = Connection::new_session() else {
        return Value::Null;
    };
    let known = known_to_shell(&bus);
    json!({
        "enabled": running(&bus),
        // GNOME looks for new extensions only when the user signs in.
        "waitingForLogin": !known && installed() && selected(),
        "available": (known || installed()) && shell_version(&bus) >= OLDEST_SHELL,
    })
}

pub fn enable() -> Result<(), String> {
    let bus = Connection::new_session().map_err(|error| error.to_string())?;
    if shell_version(&bus) < OLDEST_SHELL {
        return Err(format!(
            "The capsule extension needs GNOME {OLDEST_SHELL} or newer"
        ));
    }
    if !known_to_shell(&bus) {
        if !installed() {
            return Err("The capsule extension is not part of this installation".into());
        }
        return select();
    }
    if !call(&bus, "EnableExtension")? {
        return Err("GNOME did not turn on the capsule extension".into());
    }
    let deadline = Instant::now() + TIMEOUT;
    while !running(&bus) {
        if Instant::now() > deadline {
            return Err("The capsule extension did not start. Check that extensions are turned on in the GNOME Extensions app".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

pub fn disable() -> Result<(), String> {
    let bus = Connection::new_session().map_err(|error| error.to_string())?;
    call(&bus, "DisableExtension").map(|_| ())
}

fn on_gnome() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|display| !display.is_empty())
        && std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktops| {
            desktops
                .split(':')
                .any(|desktop| desktop.eq_ignore_ascii_case("GNOME"))
        })
}

fn running(bus: &Connection) -> bool {
    bus.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", TIMEOUT)
        .method_call("org.freedesktop.DBus", "NameHasOwner", (BUS_NAME,))
        .is_ok_and(|(owned,): (bool,)| owned)
}

fn request(
    bus: &Connection,
    interface: &str,
    method: &str,
    args: &[&str],
) -> Result<Message, String> {
    use dbus::blocking::BlockingSender;
    let mut message =
        Message::new_method_call("org.gnome.Shell", "/org/gnome/Shell", interface, method)?;
    message.set_auto_start(false);
    for arg in args {
        message = message.append1(*arg);
    }
    bus.send_with_reply_and_block(message, TIMEOUT)
        .map_err(|error| error.to_string())
}

fn call(bus: &Connection, method: &str) -> Result<bool, String> {
    request(bus, "org.gnome.Shell.Extensions", method, &[UUID])?
        .read1()
        .map_err(|error| error.to_string())
}

fn known_to_shell(bus: &Connection) -> bool {
    request(
        bus,
        "org.gnome.Shell.Extensions",
        "GetExtensionInfo",
        &[UUID],
    )
    .is_ok_and(|reply| reply.read1::<PropMap>().is_ok_and(|info| !info.is_empty()))
}

fn shell_version(bus: &Connection) -> u32 {
    request(
        bus,
        "org.freedesktop.DBus.Properties",
        "Get",
        &["org.gnome.Shell", "ShellVersion"],
    )
    .ok()
    .and_then(|reply| reply.read1::<dbus::arg::Variant<String>>().ok())
    .and_then(|version| major(&version.0))
    .unwrap_or_default()
}

fn major(version: &str) -> Option<u32> {
    version.split('.').next()?.parse().ok()
}

fn installed() -> bool {
    let system = std::env::var_os("XDG_DATA_DIRS")
        .filter(|list| !list.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")));
    std::env::split_paths(&system).chain(home).any(|root| {
        root.join("gnome-shell/extensions")
            .join(UUID)
            .join("metadata.json")
            .is_file()
    })
}

fn settings(args: &[&str]) -> Result<String, String> {
    let output = std::process::Command::new("gsettings")
        .args(args)
        .output()
        .map_err(|error| format!("gsettings: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn selected() -> bool {
    settings(&["get", "org.gnome.shell", "enabled-extensions"])
        .is_ok_and(|list| list.contains(&format!("'{UUID}'")))
}

/// The shell refuses to enable an extension it has not loaded yet, so leave the choice in the
/// setting it reads at the next sign-in.
fn select() -> Result<(), String> {
    let list = settings(&["get", "org.gnome.shell", "enabled-extensions"])?;
    match with_extension(&list) {
        Some(list) => {
            settings(&["set", "org.gnome.shell", "enabled-extensions", &list]).map(|_| ())
        }
        None => Ok(()),
    }
}

/// Adds the extension to a printed GVariant string list; `None` when it is already there.
fn with_extension(list: &str) -> Option<String> {
    let entry = format!("'{UUID}'");
    if list.contains(&entry) {
        return None;
    }
    let items = list
        .trim_start_matches("@as")
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim();
    Some(if items.is_empty() {
        format!("[{entry}]")
    } else {
        format!("[{items}, {entry}]")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choosing_the_extension_keeps_the_others() {
        assert_eq!(
            with_extension("@as []").as_deref(),
            Some("['openless@openless.top']")
        );
        assert_eq!(
            with_extension("['ding@rastersoft.com', 'ubuntu-dock@ubuntu.com']").as_deref(),
            Some("['ding@rastersoft.com', 'ubuntu-dock@ubuntu.com', 'openless@openless.top']")
        );
        assert_eq!(with_extension("['openless@openless.top']"), None);
    }

    #[test]
    fn shell_versions_compare_by_major_number() {
        assert_eq!(major("50.1"), Some(50));
        assert_eq!(major("49.beta"), Some(49));
        assert_eq!(major(""), None);
    }

    #[test]
    fn the_shipped_extension_matches_this_module() {
        const EXTENSION: &str = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../gnome-shell/openless@openless.top"
        );
        let read = |name: &str| std::fs::read_to_string(format!("{EXTENSION}/{name}")).unwrap();
        let metadata: Value = serde_json::from_str(&read("metadata.json")).unwrap();
        assert_eq!(metadata["uuid"], UUID);
        assert_eq!(metadata["shell-version"][0], OLDEST_SHELL.to_string());
        assert!(read("extension.js").contains(&format!("'{BUS_NAME}'")));
    }
}
