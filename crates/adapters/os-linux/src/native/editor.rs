use dbus::blocking::{Connection, stdintf::org_freedesktop_dbus::RequestNameReply};
use openless_dictation_contract::*;
use openless_os_common::{Document, Editor, Mutation};
use openless_values::BoxFuture;
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

pub(super) const SERVICE: &str = "org.fcitx.Fcitx5";
pub(super) const INTERFACE: &str = "org.fcitx.Fcitx.OpenLess1";
pub(super) const PATH: &str = "/openless";
pub(super) fn ime<A: dbus::arg::AppendAll, R: dbus::arg::ReadAll>(
    method: &str,
    args: A,
) -> Result<R, HostError> {
    // Keep a stable unique bus name for the lifetime of native input tickets.
    static BUS: std::sync::Mutex<Option<Connection>> = std::sync::Mutex::new(None);
    let mut connection = BUS.lock().map_err(|_| HostError::Unavailable)?;
    if connection.is_none() {
        let bus = Connection::new_session().map_err(|_| HostError::Unavailable)?;
        let reply = bus
            .request_name("com.openless.app.Input", false, false, true)
            .map_err(|_| HostError::Unavailable)?;
        if !matches!(
            reply,
            RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner
        ) {
            return Err(HostError::PermissionDenied);
        }
        *connection = Some(bus);
    }
    let bus = connection.as_ref().unwrap();
    bus.with_proxy(SERVICE, PATH, Duration::from_millis(500))
        .method_call(INTERFACE, method, args)
        .map_err(|_| HostError::Unavailable)
}
struct Ticket(String);
impl Drop for Ticket {
    fn drop(&mut self) {
        for name in ["CancelDictationTarget", "CancelSelectionTarget"] {
            let _: Result<(bool,), _> = ime(name, (&self.0,));
        }
    }
}

#[derive(Clone, PartialEq)]
struct Position {
    value: String,
    cursor: usize,
    anchor: usize,
}
impl Position {
    fn read(id: &str) -> Result<Self, HostError> {
        let (raw,): (String,) = ime("DictationTargetSurrounding", (id,))?;
        let mut fields = raw.splitn(5, '\x1f');
        let stale = HostError::StaleReceipt;
        if fields.next() != Some("1") {
            return Err(stale);
        }
        let _program = fields.next().ok_or(stale)?;
        let cursor = fields.next().ok_or(stale)?.parse().map_err(|_| stale)?;
        let anchor = fields.next().ok_or(stale)?.parse().map_err(|_| stale)?;
        let value = fields.next().ok_or(stale)?.to_owned();
        if usize::max(cursor, anchor) > value.chars().count() {
            return Err(stale);
        }
        Ok(Self {
            value,
            cursor,
            anchor,
        })
    }
    fn split(&self) -> (String, String, String) {
        let start = self.cursor.min(self.anchor);
        let end = self.cursor.max(self.anchor);
        (
            self.value.chars().take(start).collect(),
            self.value.chars().skip(start).take(end - start).collect(),
            self.value.chars().skip(end).collect(),
        )
    }
}

#[derive(Clone)]
pub struct Focus {
    ticket: Arc<Ticket>,
    program: String,
    original: Position,
    current: Position,
}
impl Focus {
    fn valid(&self) -> bool {
        let app: Result<(String,), _> = ime("DictationTargetProgram", (&self.ticket.0,));
        app.is_ok_and(|(name,)| name == self.program)
            && Position::read(&self.ticket.0).is_ok_and(|p| p == self.current)
    }
    fn confirmed(&self, text: &str) -> Mutation<Self> {
        let (prefix, _, suffix) = self.original.split();
        let expected = format!("{prefix}{text}{suffix}");
        for _ in 0..12 {
            let Ok(position) = Position::read(&self.ticket.0) else {
                break;
            };
            if position.value == expected
                && position.cursor == position.anchor
                && position.cursor == prefix.chars().count() + text.chars().count()
            {
                return Mutation::Confirmed(Self {
                    current: position,
                    ..self.clone()
                });
            }
            if position != self.current {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        Mutation::Uncertain
    }
}

pub struct Fcitx;
impl Editor for Fcitx {
    type Focus = Focus;
    fn capture(&self) -> Result<(Focus, String), HostError> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let ticket = Arc::new(Ticket(format!(
            "openless-{}-{}-{}",
            std::process::id(),
            openless_os_common::now().0,
            NEXT.fetch_add(1, Ordering::Relaxed)
        )));
        let id = &ticket.0;
        let (status,): (i32,) = ime("CaptureFocusedDictationTarget", (id,))?;
        if status != 2 {
            return Err(if status == 0 {
                HostError::PermissionDenied
            } else {
                HostError::Unsupported
            });
        }
        let (program,): (String,) = ime("DictationTargetProgram", (id,))?;
        let original = Position::read(id)?;
        let (_, selection, _) = original.split();
        if !selection.is_empty() {
            let (captured,): (String,) = ime("CaptureFocusedSelectionTarget", (id,))?;
            if captured != selection {
                return Err(HostError::StaleReceipt);
            }
        }
        let focus = Focus {
            ticket,
            program,
            current: original.clone(),
            original,
        };
        if !focus.valid() {
            return Err(HostError::StaleReceipt);
        }
        Ok((focus, selection))
    }
    fn context(&self, focus: &Focus) -> Result<ForegroundScene, HostError> {
        if !focus.valid() {
            return Err(HostError::StaleReceipt);
        }
        let application = focus.program.clone();
        let terminal = matches!(
            application.as_str(),
            "kitty"
                | "wezterm"
                | "ghostty"
                | "gnome-terminal-server"
                | "konsole"
                | "alacritty"
                | "xterm"
                | "foot"
        );
        Ok(ForegroundScene {
            application,
            browser_domain: None,
            terminal,
        })
    }
    fn replace(&self, focus: &Focus, text: &str) -> Result<Mutation<Focus>, HostError> {
        if !focus.valid() {
            return Ok(Mutation::Changed);
        }
        if text.contains('\0') {
            return Ok(Mutation::Rejected);
        }
        let (_, source, _) = focus.original.split();
        let id = &focus.ticket.0;
        let result: Result<(i32,), _> = if source.is_empty() {
            ime("CommitDictationTarget", (id, text))
        } else {
            ime("ApplyFocusedSelectionTarget", (id, source, text))
        };
        Ok(match result {
            Ok((0,)) => Mutation::Changed,
            Ok((-1,)) => Mutation::Rejected,
            Ok((1,)) => focus.confirmed(text),
            _ => Mutation::Uncertain,
        })
    }
    fn observed(&self, focus: &Focus) -> Result<String, HostError> {
        let (prefix, _, suffix) = focus.original.split();
        let current = Position::read(&focus.ticket.0)?;
        current
            .value
            .strip_prefix(&prefix)
            .and_then(|s| s.strip_suffix(&suffix))
            .map(str::to_string)
            .ok_or(HostError::StaleReceipt)
    }
    fn restore(&self, focus: &Focus, original: &str) -> Result<Mutation<Focus>, HostError> {
        if !focus.valid() {
            return Ok(Mutation::Changed);
        }
        Ok(match ime("RevertSelectionTarget", (&focus.ticket.0,)) {
            Ok((true,)) => focus.confirmed(original),
            Ok((false,)) => Mutation::Changed,
            Err(_) => Mutation::Uncertain,
        })
    }
}
impl Fcitx {
    pub fn icon(document: &Document<Self>, target: TargetReceipt) -> Result<Vec<u8>, HostError> {
        document.at_target(target, |editor, focus| {
            let name = editor.context(focus)?.application;
            if name.contains('/') || name.is_empty() {
                return Err(HostError::Unavailable);
            }
            for base in [
                "/usr/share/icons/hicolor/64x64/apps",
                "/usr/share/icons/hicolor/128x128/apps",
                "/usr/share/pixmaps",
            ] {
                let file = PathBuf::from(base).join(format!("{name}.png"));
                if file.metadata().is_ok_and(|m| m.len() < 4_000_000)
                    && let Ok(icon) = std::fs::read(file)
                {
                    return Ok(icon);
                }
            }
            Err(HostError::Unavailable)
        })
    }
}
impl Clipboard for Fcitx {
    fn copy(&self, text: String) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async move {
            let mut command = if super::wayland() {
                Command::new("wl-copy")
            } else {
                let mut cmd = Command::new("xclip");
                cmd.args(["-selection", "clipboard"]);
                cmd
            };
            let mut child = command
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_| HostError::Unavailable)?;
            let written = child.stdin.take().unwrap().write_all(text.as_bytes());
            if child.wait().is_ok_and(|status| status.success()) && written.is_ok() {
                Ok(())
            } else {
                Err(HostError::Unavailable)
            }
        })
    }
}
