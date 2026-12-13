//! Same-user Linux CLI for hosts that already own a running Core.
use crate::{ctl, host, Host};
use openless_core::{OpenLessBackend, SettingsRuntime};
use openless_linux_host::TextAccess;
use std::{path::Path, sync::Arc};
use tokio::runtime::Runtime;

pub use crate::voice_edit::VoiceEdit;
pub use crate::shortcut_capture::{Control as ShortcutControl, Lease as ShortcutLease};
pub use host::{claim_single_instance, InstanceGuard};

pub fn terminal_entry(args: &[String], version: &str) -> Option<i32> {
    match args.get(1).map(String::as_str) {
        Some("ctl" | "cli" | "--ctl") => Some(ctl::run_cli(&args[2..])),
        Some("--version") => {
            println!("OpenLess {version}");
            Some(0)
        }
        Some("--help" | "-h") => {
            println!("OpenLess [--minimized | --headless | ctl <command>]");
            Some(0)
        }
        _ if host::headless_mode(args, std::env::var("OPENLESS_EDITION").ok().as_deref()) => {
            crate::run();
            Some(0)
        }
        _ => None,
    }
}

pub struct NativeControl {
    host: Arc<Host>,
    lease: Arc<ctl::transport::SocketLease>,
}

impl NativeControl {
    pub fn attach(
        backend: Arc<OpenLessBackend>,
        executor: Arc<Runtime>,
        settings: Arc<dyn SettingsRuntime>,
        text_access: Arc<TextAccess>,
        directory: &Path,
    ) -> std::io::Result<Self> {
        let mut state = crate::host_state(false, text_access.clone());
        state.ask = Some(Arc::new(crate::ask::AskHost::new(
            backend.clone(),
            directory.to_owned(),
            text_access.clone(),
            executor.handle().clone(),
        )));
        state.backend = Some(backend);
        state.runtime = Some(executor);
        state.settings_runtime = Some(settings);
        let host = Arc::new(state);
        let lease = ctl::spawn_server(host.clone())
            .ok_or_else(|| std::io::Error::other("OpenLess control socket unavailable"))?;
        let shutdown = host.shutdown.clone();
        std::thread::spawn(move || {
            if !shutdown.is_requested() && text_access.enable().is_ok() && shutdown.is_requested() {
                text_access.disable();
            }
        });
        Ok(Self { host, lease })
    }

    pub fn editor(&self) -> (Arc<VoiceEdit>, Arc<TextAccess>) {
        (self.host.voice_edit.clone(), self.host.text_access.clone())
    }

    pub fn is_stopping(&self) -> bool {
        self.host.shutdown.is_requested()
    }

    pub fn shortcut_control(&self) -> Arc<ShortcutControl> {
        self.host.shortcut_recording_active.clone()
    }

    pub fn global_shortcuts(&self) -> Arc<openless_linux_host::GlobalShortcuts> {
        self.host.global_shortcuts.clone()
    }

    pub fn set_x11_active(&self, active: bool) {
        self.host
            .x11_hotkeys_active
            .store(active, std::sync::atomic::Ordering::Release);
    }
}

impl Drop for NativeControl {
    fn drop(&mut self) {
        self.host.shutdown.request();
        self.host.text_access.disable();
        self.lease.cleanup();
    }
}
