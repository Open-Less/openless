//! XDG Desktop Portal `FileChooser` adapter (`org.freedesktop.portal.FileChooser`).
//!
//! Provides native file/directory open & save dialogs across KDE, GNOME, Sway,
//! and Hyprland without requiring `kdialog` or `zenity`. Distinguishes explicit
//! user cancellation (`response == 1` -> `Ok(None)`) from portal unavailability
//! (`Err(PortalPickerError::Unavailable)`), so callers only fall back to CLI
//! dialogs when the portal itself is absent.
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dbus::arg::{PropMap, RefArg, Variant};
use dbus::blocking::SyncConnection;
use dbus::channel::Sender;

const DEST: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const API: &str = "org.freedesktop.portal.FileChooser";
const TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortalPickerMode<'a> {
    Directory {
        title: &'a str,
    },
    OpenFile {
        title: &'a str,
        filter_label: &'a str,
        glob: &'a str,
    },
    SaveFile {
        title: &'a str,
        current_name: &'a str,
        filter_label: &'a str,
        glob: &'a str,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortalPickerError {
    Unavailable(String),
    Failed(String),
}

fn method_error(error: dbus::Error) -> PortalPickerError {
    // Only absent/unsupported APIs permit another dialog backend. Denial,
    // timeout or an ambiguous failure may already have opened a portal request.
    let absent = matches!(
        error.name(),
        Some(
            "org.freedesktop.DBus.Error.ServiceUnknown"
                | "org.freedesktop.DBus.Error.NameHasNoOwner"
                | "org.freedesktop.DBus.Error.UnknownMethod"
                | "org.freedesktop.DBus.Error.UnknownInterface"
                | "org.freedesktop.DBus.Error.UnknownObject"
                | "org.freedesktop.DBus.Error.NotSupported"
                | "org.freedesktop.portal.Error.NotSupported"
        )
    );
    let message = format!("Desktop file chooser: {error}");
    if absent {
        PortalPickerError::Unavailable(message)
    } else {
        PortalPickerError::Failed(message)
    }
}

fn token() -> String {
    format!("ol{}", uuid::Uuid::new_v4().simple())
}

fn filter_option(label: &str, glob: &str) -> Variant<Box<dyn RefArg>> {
    // Portal FileChooser filters type: a(sa(us)) where u=0 means glob pattern.
    let patterns = glob.split_ascii_whitespace().map(|pattern| (0u32, pattern.to_owned())).collect::<Vec<_>>();
    let filters = vec![(label.to_owned(), patterns)];
    Variant(Box::new(filters))
}

/// Invokes `org.freedesktop.portal.FileChooser` and waits for the user's choice.
/// Returns `Ok(None)` when the user cancels the dialog.
pub fn pick_via_portal(mode: PortalPickerMode<'_>) -> Result<Option<PathBuf>, PortalPickerError> {
    let connection = SyncConnection::new_session().map_err(|error| {
        PortalPickerError::Unavailable(format!("session bus unavailable: {error}"))
    })?;
    let dbus_proxy =
        connection.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", TIMEOUT);
    let (owner,): (String,) = dbus_proxy
        .method_call("org.freedesktop.DBus", "GetNameOwner", (DEST,))
        .map_err(method_error)?;

    let handle = token();
    let sender = connection
        .unique_name()
        .to_string()
        .trim_start_matches(':')
        .replace('.', "_");
    let expected = format!("/org/freedesktop/portal/desktop/request/{sender}/{handle}");
    let response: Arc<Mutex<Option<(u32, PropMap)>>> = Arc::new(Mutex::new(None));
    let slot = Arc::clone(&response);
    let rule = dbus::message::MatchRule::new_signal("org.freedesktop.portal.Request", "Response")
        .with_sender(owner.clone())
        .with_path(expected.clone());
    let signal = connection
        .add_match(rule, move |value: (u32, PropMap), _, _| {
            *slot.lock().unwrap() = Some(value);
            true
        })
        .map_err(method_error)?;

    let portal = connection.with_proxy(owner.as_str(), PATH, TIMEOUT);
    let mut options: PropMap = PropMap::new();
    options.insert("handle_token".into(), Variant(Box::new(handle)));
    options.insert("modal".into(), Variant(Box::new(true)));
    let parent=crate::portal_context::parent();
    if let Some(token)=crate::portal_context::activation(){options.insert("activation_token".into(),Variant(Box::new(token)));}

    let call_result: Result<(dbus::Path<'static>,), dbus::Error> = match mode {
        PortalPickerMode::Directory { title } => {
            options.insert("directory".into(), Variant(Box::new(true)));
            portal.method_call(API, "OpenFile", (parent.as_str(), title, options))
        }
        PortalPickerMode::OpenFile {
            title,
            filter_label,
            glob,
        } => {
            options.insert("filters".into(), filter_option(filter_label, glob));
            portal.method_call(API, "OpenFile", (parent.as_str(), title, options))
        }
        PortalPickerMode::SaveFile {
            title,
            current_name,
            filter_label,
            glob,
        } => {
            options.insert(
                "current_name".into(),
                Variant(Box::new(current_name.to_string())),
            );
            options.insert("filters".into(), filter_option(filter_label, glob));
            portal.method_call(API, "SaveFile", (parent.as_str(), title, options))
        }
    };

    let outcome = (|| -> Result<Option<PathBuf>, PortalPickerError> {
        let (path,) = call_result.map_err(method_error)?;
        if path.to_string() != expected {
            return Err(PortalPickerError::Failed(
                "Portal returned unexpected request handle".into(),
            ));
        }
        let deadline = Instant::now() + Duration::from_secs(300);
        loop {
            if let Some((code, results)) = response.lock().unwrap().take() {
                return match code {
                    0 => {
                        let uri = first_uri(&results).ok_or_else(|| {
                            PortalPickerError::Failed("Portal returned no selected URI".into())
                        })?;
                        let decoded = decode_file_uri(&uri).ok_or_else(|| {
                            PortalPickerError::Failed(
                                "Portal returned an unsupported non-local URI".into(),
                            )
                        })?;
                        Ok(Some(decoded))
                    }
                    1 => Ok(None),
                    other => Err(PortalPickerError::Failed(format!(
                        "Portal file chooser closed with status {other}"
                    ))),
                };
            }
            if Instant::now() >= deadline {
                if let Ok(mut message) = dbus::Message::new_method_call(
                    owner.as_str(),
                    path.clone(),
                    "org.freedesktop.portal.Request",
                    "Close",
                ) {
                    message.set_no_reply(true);
                    let _ = connection.send(message);
                }
                return Err(PortalPickerError::Failed(
                    "Portal file chooser timed out; request was closed".into(),
                ));
            }
            connection
                .process(Duration::from_millis(250))
                .map_err(|error| PortalPickerError::Failed(format!("Portal bus error: {error}")))?;
        }
    })();

    let _ = connection.remove_match(signal);
    outcome
}

fn first_uri(results: &PropMap) -> Option<String> {
    let uris = results.get("uris")?.0.as_iter()?;
    for item in uris {
        if let Some(s) = item.as_str() {
            return Some(s.to_string());
        }
        if let Some(mut inner) = item.as_iter() {
            if let Some(s) = inner.next().and_then(|v| v.as_str()) {
                return Some(s.to_string());
            }
        }
    }
    None
}

/// Decodes a local `file:///...` URI (including UTF-8 percent-encoding) into an
/// absolute `PathBuf`. Rejects non-file schemes and non-local hosts.
pub fn decode_file_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path_part = if let Some(local) = rest.strip_prefix("localhost/") {
        format!("/{local}")
    } else if rest.starts_with('/') {
        rest.to_string()
    } else {
        return None;
    };
    let bytes = path_part.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            decoded.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            decoded.push(bytes[i]);
            i += 1;
        }
    }
    if decoded.contains(&0) {
        return None;
    }
    let text = String::from_utf8(decoded).ok()?;
    let path = PathBuf::from(text);
    path.is_absolute().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_missing_portal_apis_allow_dialog_fallback() {
        for name in [
            "org.freedesktop.DBus.Error.UnknownMethod",
            "org.freedesktop.DBus.Error.NameHasNoOwner",
        ] {
            assert!(matches!(
                method_error(dbus::Error::new_custom(name, "test")),
                PortalPickerError::Unavailable(_)
            ));
        }
        for name in [
            "org.freedesktop.DBus.Error.AccessDenied",
            "org.freedesktop.portal.Error.NotAllowed",
            "org.freedesktop.DBus.Error.NoReply",
            "org.freedesktop.DBus.Error.TimedOut",
            "org.freedesktop.portal.Error.Failed",
            "org.freedesktop.portal.Error.NotFound",
        ] {
            assert!(matches!(
                method_error(dbus::Error::new_custom(name, "test")),
                PortalPickerError::Failed(_)
            ));
        }
        assert!(decode_file_uri("file:///bad%").is_none());
        assert!(decode_file_uri("file:///bad%2").is_none());
    }

    #[test]
    fn decodes_local_utf8_and_spaced_file_uris_and_rejects_remote_uris() {
        assert_eq!(
            decode_file_uri("file:///home/user/My%20Docs/%E4%B8%AD%E6%96%87.zip"),
            Some(PathBuf::from("/home/user/My Docs/\u{4e2d}\u{6587}.zip"))
        );
        assert_eq!(
            decode_file_uri("file://localhost/tmp/test.wav"),
            Some(PathBuf::from("/tmp/test.wav"))
        );
        assert!(decode_file_uri("https://example.com/a.zip").is_none());
        assert!(decode_file_uri("file://remote-host/share/a.zip").is_none());
        assert!(decode_file_uri("file:///tmp/bad%00name").is_none());
    }
}
