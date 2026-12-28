//! Passive discovery. A pathname alone may be a systemd activation socket.
//! Only contact a transport when the current user's daemon holds the listener.
use std::{
    env, fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub struct Servers {
    pub pipewire: Option<PathBuf>,
    pub pulse: Option<PathBuf>,
}

fn env_path(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

fn configured_sockets() -> Servers {
    let runtime = env_path("XDG_RUNTIME_DIR");
    let remote = env_path("PIPEWIRE_REMOTE").unwrap_or_else(|| PathBuf::from("pipewire-0"));
    let pipewire = if remote.is_absolute() {
        Some(remote)
    } else {
        env_path("PIPEWIRE_RUNTIME_DIR")
            .or_else(|| runtime.clone())
            .map(|dir| dir.join(remote))
    };
    let pulse = match env::var("PULSE_SERVER").ok().filter(|s| !s.is_empty()) {
        Some(value) => value
            .strip_prefix("unix:")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute()),
        None => env_path("PULSE_RUNTIME_PATH")
            .or_else(|| runtime.map(|dir| dir.join("pulse")))
            .map(|dir| dir.join("native")),
    };
    Servers { pipewire, pulse }
}

fn listener<'a>(line: &'a str, path: &Path) -> Option<&'a str> {
    // /proc/net/unix lists seven whitespace-separated fields followed by
    // the complete pathname, which can itself contain spaces.
    let mut tail = line;
    let mut next = || {
        let (field, rest) = tail.split_at(tail.find(char::is_whitespace)?);
        tail = rest.trim_start();
        Some(field)
    };
    for _ in 0..3 {
        next()?;
    }
    if next()? != "00010000" || next()? != "0001" || next()? != "01" {
        return None;
    }
    let inode = next()?;
    (Path::new(tail) == path).then_some(inode)
}

fn listener_fd(sockets: &str, path: Option<&Path>) -> Option<PathBuf> {
    let path = fs::canonicalize(path?).ok()?;
    let inode = sockets.lines().find_map(|line| listener(line, &path))?;
    Some(format!("socket:[{inode}]").into())
}

pub fn discover() -> Servers {
    let configured = configured_sockets();
    let Ok(sockets) = fs::read_to_string("/proc/net/unix") else {
        return Servers::default();
    };
    let wire = listener_fd(&sockets, configured.pipewire.as_deref());
    let pulse = listener_fd(&sockets, configured.pulse.as_deref());
    if wire.is_none() && pulse.is_none() {
        return Servers::default();
    }
    let Ok(processes) = fs::read_dir("/proc") else {
        return Servers::default();
    };
    let mut running = Servers::default();
    // SAFETY: geteuid takes no pointers and has no preconditions.
    let uid = unsafe { libc::geteuid() };
    for entry in processes.flatten() {
        if !entry
            .file_name()
            .as_encoded_bytes()
            .iter()
            .all(u8::is_ascii_digit)
            || !entry.metadata().is_ok_and(|m| m.uid() == uid)
        {
            continue;
        }
        let path = entry.path();
        let Ok(comm) = fs::read_to_string(path.join("comm")) else {
            continue;
        };
        let (fd, socket, found) = match comm.trim() {
            "pipewire" => (&wire, &configured.pipewire, &mut running.pipewire),
            "pulseaudio" | "pipewire-pulse" => (&pulse, &configured.pulse, &mut running.pulse),
            _ => continue,
        };
        if let Some(fd) = fd {
            if fs::read_dir(path.join("fd")).is_ok_and(|mut fds| {
                fds.any(|f| f.ok().and_then(|e| fs::read_link(e.path()).ok()).as_ref() == Some(fd))
            }) {
                found.clone_from(socket);
            }
        }
        if (wire.is_none() || running.pipewire.is_some())
            && (pulse.is_none() || running.pulse.is_some())
        {
            break;
        }
    }
    running
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_an_exact_listening_stream_even_for_paths_with_spaces() {
        let path = Path::new("/run/a b/pipewire-0");
        let socket = "0000: 00000002 00000000 00010000 0001 01 43719 /run/a b/pipewire-0";
        assert_eq!(listener(socket, path), Some("43719"));
        assert!(listener(socket, Path::new("/run/a")).is_none());
        assert!(listener(&socket.replace("00010000", "00000000"), path).is_none());
        assert!(listener(&socket.replace("0001 01", "0002 01"), path).is_none());
        assert!(listener("0000: 0", path).is_none());
    }
}
