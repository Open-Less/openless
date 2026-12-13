use std::io::{BufRead, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use openless_desktop_bridge::host::NativeWindow;
use openless_desktop_bridge::panels::Panels;
use std::sync::atomic::{AtomicBool, Ordering};

mod history;
mod panels;
mod models;

#[derive(Default)]
struct VoiceEditFeedback {
    revision: u64,
    error: Option<String>,
}

pub(super) struct Desktop {
    main: NativeWindow,
    panels: Panels,
    stopped: AtomicBool,
    stop_events: tokio::sync::Notify,
    intent: std::sync::Mutex<Option<openless_core::SessionId>>,
    voice_edit_feedback: std::sync::Mutex<VoiceEditFeedback>,
}

impl Desktop {
    #[cfg(feature = "qa-harness")]
    pub(super) fn panel_pid(&self, panel: openless_desktop_bridge::Panel) -> Option<u32> {
        self.panels.pid(panel)
    }

    pub(super) fn active(&self) -> bool {
        !self.stopped.load(Ordering::Acquire)
    }

    fn voice_edit_finished_waiting(&self, error: Option<String>) {
        let mut feedback = self.voice_edit_feedback.lock().unwrap();
        feedback.revision += 1;
        feedback.error = error;
    }

    pub(super) fn suspend(&self) {
        self.panels.stop();
        self.voice_edit_finished_waiting(None);
        *self.intent.lock().unwrap() = None;
    }

    pub(super) fn stop(&self) -> bool {
        if self.stopped.swap(true, Ordering::AcqRel) {
            return false;
        }
        self.stop_events.notify_one();
        self.suspend();
        self.main.stop();
        true
    }
}

pub(super) fn isolated_qa() -> bool {
    #[cfg(feature = "qa-harness")]
    {
        openless_linux_host::session_lifecycle::isolated_desktop()
    }
    #[cfg(not(feature = "qa-harness"))]
    {
        false
    }
}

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
    let panel_host = Arc::downgrade(host);
    let panels = Panels::new(
        runtime.handle().clone(),
        executable.clone(),
        locale.clone(),
        move |panel, command, args| {
            let host = panel_host.upgrade().ok_or("Desktop host stopped")?;
            panels::dispatch(&host, panel, command, args)
        },
    );
    let fallback_host = Arc::downgrade(host);
    let window = NativeWindow::new(
        runtime.handle().clone(),
        executable,
        locale,
        backend.clone(),
        move |command, args| {
            let host = weak_host.upgrade().ok_or("Desktop host stopped")?;
            if command == "preview_recording_cue" {
                openless_linux_host::play_cue_start();
                return Ok(serde_json::Value::Null);
            }
            if command == "set_remote_locale" {
                if let Some(desktop) = host.desktop.get() {
                    desktop.panels.update_interface(args["locale"].as_str(), None);
                }
            }
            if let Some(result) = history::dispatch(&host, command, args) {
                return result;
            }
            if command == "desktop_about" {
                return Ok(serde_json::json!({
                    "version": openless_linux_host::update_check::app_version(),
                    "os": std::env::consts::OS,
                    "arch": std::env::consts::ARCH,
                }));
            }
            if command.starts_with("desktop_model_") {
                return models::dispatch(&host, command, args);
            }
            let mut result = crate::dispatch_control(&host, command, args)
                .map_err(|error| error.to_string())?;
            if command == "get_linux_text_access_status" {
                if let Some(desktop) = host.desktop.get() {
                    let feedback = desktop.voice_edit_feedback.lock().unwrap();
                    result["voiceEditRevision"] = serde_json::json!(feedback.revision);
                    result["voiceEditError"] = serde_json::json!(feedback.error);
                }
            }
            Ok(result)
        },
        move || {
            if let Some(host) = fallback_host.upgrade() {
                fallback(&host);
            }
        },
    );
    let desktop = Desktop {
        main: window,
        panels,
        stopped: AtomicBool::new(false),
        stop_events: Default::default(),
        intent: Default::default(),
        voice_edit_feedback: Default::default(),
    };
    if host.desktop.set(desktop).is_err() {
        return false;
    }
    let control_host = host.clone();
    let control = std::thread::Builder::new()
        .name("openless-desktop-control".into())
        .spawn(move || {
            let host = control_host;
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
                            window.active()
                                && window
                                    .main
                                    .show()
                                    .map_err(|error| {
                                        log::warn!("[linux-desktop] helper spawn failed: {error}");
                                    })
                                    .is_ok()
                        });
                        if !shown {
                            fallback(&host);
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
        .is_ok();
    if control {
        panels::listen(host.clone(), backend.clone(), runtime.handle());
    } else if let Some(desktop) = host.desktop.get() {
        desktop.stop();
    }
    control
}

fn fallback(host: &crate::Host) {
    if let Some(desktop) = host.desktop.get() {
        if !desktop.stop() {
            return;
        }
        if let Some(ask) = &host.ask {
            ask.desktop.hide();
        }
    }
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
