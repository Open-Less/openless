use std::io::{BufRead, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use openless_desktop_bridge::host::NativeWindow;

pub(super) fn initialize(host: &Arc<crate::Host>) -> bool {
    if !requested(
        host.headless,
        std::env::var("OPENLESS_DESKTOP_UI").ok().as_deref(),
        std::env::var("OPENLESS_QT_DESKTOP_CONTROL").ok().as_deref(),
    ) {
        return false;
    }
    let Some(executable) = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(|parent| parent.join("openless-egui")))
    else {
        return false;
    };
    if !std::fs::metadata(&executable)
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
    {
        log::warn!("[linux-desktop] egui helper unavailable; keeping Qt main window");
        return false;
    }
    let (Some(backend), Some(runtime)) = (&host.backend, &host.runtime) else {
        return false;
    };
    let weak_host = Arc::downgrade(host);
    let locale = openless_linux_host::LocalePref::from_tag("system")
        .resolve()
        .tag()
        .to_owned();
    let window = NativeWindow::new(
        runtime.handle().clone(),
        executable,
        locale,
        backend.clone(),
        move |command, args| {
            let host = weak_host.upgrade().ok_or("Desktop host stopped")?;
            crate::dispatch_control(&host, command, args).map_err(|error| error.to_string())
        },
        fallback,
    );
    if host.desktop.set(window).is_err() {
        return false;
    }
    let host = host.clone();
    std::thread::Builder::new()
        .name("openless-desktop-control".into())
        .spawn(move || {
            let mut input = std::io::stdin().lock();
            loop {
                let mut line = Vec::new();
                match Read::by_ref(&mut input)
                    .take(128)
                    .read_until(b'\n', &mut line)
                {
                    Ok(0) | Err(_) => break,
                    Ok(_) if line == b"OPENLESS_DESKTOP_SHOW\n" => {
                        if host.shutdown.is_requested() {
                            break;
                        }
                        let shown = host.desktop.get().is_some_and(|window| {
                            window
                                .show()
                                .map_err(|error| {
                                    log::warn!("[linux-desktop] helper spawn failed: {error}");
                                })
                                .is_ok()
                        });
                        if !shown {
                            fallback();
                            break;
                        }
                        if host.shutdown.is_requested() {
                            break;
                        }
                    }
                    _ => break,
                }
            }
            if let Some(window) = host.desktop.get() {
                window.stop();
            }
        })
        .is_ok()
}

fn fallback() {
    println!("OPENLESS_DESKTOP_FALLBACK");
    let _ = std::io::stdout().flush();
}

fn requested(headless: bool, renderer: Option<&str>, control: Option<&str>) -> bool {
    !headless && renderer.unwrap_or("egui") == "egui" && control == Some("1")
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_explicit_qt_desktop_ownership_enables_egui() {
        assert!(super::requested(false, Some("egui"), Some("1")));
        assert!(!super::requested(true, Some("egui"), Some("1")));
        assert!(!super::requested(false, Some("egui"), None));
        assert!(super::requested(false, None, Some("1")));
        assert!(!super::requested(false, None, None));
        assert!(!super::requested(false, Some("web"), Some("1")));
        assert!(!super::requested(false, Some("qt"), Some("1")));
    }
}
