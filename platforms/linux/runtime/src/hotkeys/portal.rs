use super::HotkeyRuntimeDeps;
use openless_core::UserPreferences;
use openless_linux_host::LinuxDesktopSession;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

fn should_restore_portal_on_startup(
    headless: bool,
    session: LinuxDesktopSession,
    dbus_available: bool,
    marker_present: bool,
) -> bool {
    !headless && session == LinuxDesktopSession::Wayland && dbus_available && marker_present
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CapturePortalResume {
    None,
    PassiveRestore,
    NeedsReauthorization,
}

fn capture_portal_resume(
    was_portal_active: bool,
    marker_present: bool,
    bindings_unchanged: bool,
) -> CapturePortalResume {
    if !was_portal_active || !marker_present {
        CapturePortalResume::None
    } else if bindings_unchanged {
        CapturePortalResume::PassiveRestore
    } else {
        CapturePortalResume::NeedsReauthorization
    }
}

#[cfg(test)]
type RestoreHook = Box<dyn FnOnce() + Send + 'static>;

struct ReservedRestoreGuard {
    portal: Arc<openless_linux_host::GlobalShortcuts>,
    token: u64,
    active: bool,
}

impl ReservedRestoreGuard {
    fn disarm(&mut self) {
        self.active = false;
    }
}

impl Drop for ReservedRestoreGuard {
    fn drop(&mut self) {
        if self.active {
            self.portal.release_reserved_restore(self.token);
        }
    }
}

struct PortalRestoreTask {
    done: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    revoke_on_commit: Arc<AtomicBool>,
    token: u64,
    handle: std::thread::JoinHandle<()>,
}

impl PortalRestoreTask {
    fn start(
        portal: Arc<openless_linux_host::GlobalShortcuts>,
        prefs: &UserPreferences,
        marker: PathBuf,
        shutdown: Arc<crate::lifecycle::Shutdown>,
        stop: Arc<AtomicBool>,
        waker: std::thread::Thread,
        #[cfg(test)] before_execute: Option<RestoreHook>,
    ) -> Option<Self> {
        let cancel = Arc::new(AtomicBool::new(false));
        let token = match portal.reserve_restore(prefs, Arc::clone(&cancel)) {
            Ok(Some(token)) => token,
            Ok(None) => return None,
            Err(error) => {
                log::warn!("Desktop shortcuts restore skipped: {error}");
                return None;
            }
        };
        let mut guard = ReservedRestoreGuard {
            portal: Arc::clone(&portal),
            token,
            active: true,
        };
        let done = Arc::new(AtomicBool::new(false));
        let revoke_on_commit = Arc::new(AtomicBool::new(false));
        let done_for_thread = Arc::clone(&done);
        let cancel_for_thread = Arc::clone(&cancel);
        let revoke_for_thread = Arc::clone(&revoke_on_commit);
        let handle = std::thread::Builder::new()
            .name("openless-portal-restore".into())
            .spawn(move || {
                #[cfg(test)]
                if let Some(hook) = before_execute {
                    hook();
                }
                if !cancel_for_thread.load(Ordering::Acquire)
                    && !stop.load(Ordering::Acquire)
                    && !shutdown.is_requested()
                    && marker.is_file()
                {
                    guard.disarm();
                    match portal.run_reserved_restore(token, Arc::clone(&cancel_for_thread)) {
                        Err(error) => {
                            if !cancel_for_thread.load(Ordering::Acquire) {
                                log::warn!("Desktop shortcuts need authorization: {error}");
                            }
                        }
                        Ok(()) => {
                            if revoke_for_thread.load(Ordering::Acquire)
                                || stop.load(Ordering::Acquire)
                                || shutdown.is_requested()
                                || !marker.is_file()
                            {
                                portal.disable_if_token(token);
                            }
                        }
                    }
                } else {
                    drop(guard);
                }
                done_for_thread.store(true, Ordering::Release);
                waker.unpark();
            })
            .ok()?;
        Some(Self {
            done,
            cancel,
            revoke_on_commit,
            token,
            handle,
        })
    }

    fn is_done(&self) -> bool {
        self.done.load(Ordering::Acquire)
    }

    fn cancel_for_capture(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    fn cancel_for_invalidation(&self) {
        self.revoke_on_commit.store(true, Ordering::Release);
        self.cancel.store(true, Ordering::Release);
    }

    fn join(self) {
        let _ = self.handle.join();
    }
}

pub(super) struct PortalRestore<'a> {
    deps: &'a HotkeyRuntimeDeps,
    session: LinuxDesktopSession,
    dbus_available: bool,
    marker: PathBuf,
    stop: &'a Arc<AtomicBool>,
    task: Option<PortalRestoreTask>,
    retired_tasks: Vec<PortalRestoreTask>,
}

impl<'a> PortalRestore<'a> {
    pub(super) fn new(
        deps: &'a HotkeyRuntimeDeps,
        session: LinuxDesktopSession,
        dbus_available: bool,
        marker: PathBuf,
        stop: &'a Arc<AtomicBool>,
    ) -> Self {
        Self {
            deps,
            session,
            dbus_available,
            marker,
            stop,
            task: None,
            retired_tasks: Vec::new(),
        }
    }

    fn reap_retired(&mut self) {
        let mut idx = 0;
        while idx < self.retired_tasks.len() {
            if self.retired_tasks[idx].is_done() {
                let task = self.retired_tasks.swap_remove(idx);
                task.join();
            } else {
                idx += 1;
            }
        }
    }

    pub(super) fn start_if_eligible(&mut self, prefs: &UserPreferences) {
        #[cfg(test)]
        self.start_if_eligible_inner(prefs, None);
        #[cfg(not(test))]
        self.start_if_eligible_inner(prefs);
    }

    fn start_if_eligible_inner(
        &mut self,
        prefs: &UserPreferences,
        #[cfg(test)] before_execute: Option<RestoreHook>,
    ) {
        self.reap_retired();
        if self.task.is_some()
            || !should_restore_portal_on_startup(
                self.deps.headless,
                self.session,
                self.dbus_available,
                self.marker.is_file(),
            )
        {
            return;
        }
        let task = PortalRestoreTask::start(
            Arc::clone(&self.deps.global),
            prefs,
            self.marker.clone(),
            Arc::clone(&self.deps.shutdown),
            Arc::clone(self.stop),
            std::thread::current(),
            #[cfg(test)]
            before_execute,
        );
        if task.is_some() {
            self.deps.discovery.set_portal_restoring(true);
        }
        self.task = task;
    }

    pub(super) fn poll_done(&mut self) {
        self.reap_retired();
        if self.task.as_ref().is_some_and(PortalRestoreTask::is_done) {
            if let Some(task) = self.task.take() {
                task.join();
            }
            self.deps.discovery.set_portal_restoring(false);
        }
    }

    pub(super) fn on_bindings_changed(&mut self, prefs: &UserPreferences) {
        self.reap_retired();
        let mut cancelled_active_task = false;
        if let Some(task) = self.task.take() {
            task.cancel_for_invalidation();
            cancelled_active_task = true;
            if task.is_done() {
                task.join();
            } else {
                self.retired_tasks.push(task);
            }
            self.deps.discovery.set_portal_restoring(false);
        }
        let invalidated = self.deps.global.check_preferences_changed(prefs);
        let marker_present = self.marker.is_file();
        if invalidated {
            if marker_present {
                self.deps.discovery.set_portal_reauth_required(true);
            }
        } else if cancelled_active_task && marker_present {
            self.deps.global.mark_reauthorization_required();
            self.deps.discovery.set_portal_reauth_required(true);
        }
    }

    pub(super) fn cancel_for_capture(&mut self) -> bool {
        for task in self.retired_tasks.drain(..) {
            task.cancel_for_invalidation();
            self.deps.global.disable_if_token(task.token);
            task.join();
        }
        let Some(task) = self.task.take() else {
            return false;
        };
        let was_running = !task.is_done();
        task.cancel_for_capture();
        self.deps.global.cancel_pending_token(task.token);
        task.join();
        self.deps.discovery.set_portal_restoring(false);
        was_running || self.deps.global.status()["enabled"] == true
    }

    pub(super) fn resume_after_capture(
        &mut self,
        was_portal_active: bool,
        bindings_unchanged: bool,
        prefs: &UserPreferences,
    ) {
        match capture_portal_resume(was_portal_active, self.marker.is_file(), bindings_unchanged) {
            CapturePortalResume::PassiveRestore => {
                self.deps.discovery.set_portal_reauth_required(false);
                self.start_if_eligible(prefs);
            }
            CapturePortalResume::NeedsReauthorization => {
                self.deps.global.mark_reauthorization_required();
                self.deps.discovery.set_portal_reauth_required(true);
            }
            CapturePortalResume::None => {
                self.deps.discovery.set_portal_reauth_required(false);
            }
        }
    }

    pub(super) fn clear_stale_reauth(&self) {
        if self.deps.global.status()["enabled"] == true || !self.marker.is_file() {
            self.deps.discovery.set_portal_reauth_required(false);
        }
    }

    pub(super) fn cancel(&mut self) {
        if let Some(task) = self.task.take() {
            task.cancel_for_invalidation();
            self.deps.global.disable_if_token(task.token);
            task.join();
        }
        for task in self.retired_tasks.drain(..) {
            task.cancel_for_invalidation();
            self.deps.global.disable_if_token(task.token);
            task.join();
        }
        self.deps.discovery.set_portal_restoring(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openless_core::shared_types::{HotkeyMode, HotkeyStatusState, ShortcutBinding};
    use openless_core::{BackendConfig, BackendDependencies, OpenLessBackend};
    use openless_linux_host::LinuxPlatformState;
    use std::sync::mpsc;
    use std::time::Duration;

    fn test_deps(dir: &std::path::Path) -> HotkeyRuntimeDeps {
        openless_linux_host::install_host_ports().unwrap();
        let runtime = Arc::new(tokio::runtime::Runtime::new().unwrap());
        let backend = Arc::new(
            OpenLessBackend::new(
                BackendConfig {
                    data_dir: dir.to_owned(),
                    ..BackendConfig::for_profile(
                        openless_linux_host::default_linux_platform_profile(),
                    )
                },
                BackendDependencies::unsupported(),
            )
            .unwrap(),
        );
        let (host_events, _rx) = tokio::sync::mpsc::channel(8);
        HotkeyRuntimeDeps {
            headless: false,
            backend,
            runtime,
            shutdown: Arc::default(),
            voice_edit: Default::default(),
            host_events,
            mic_monitor: Default::default(),
            global: Default::default(),
            discovery: Default::default(),
            text_access: Default::default(),
            capture: Default::default(),
        }
    }

    #[test]
    fn portal_startup_and_capture_policies_stay_passive_and_marker_gated() {
        assert!(should_restore_portal_on_startup(
            false,
            LinuxDesktopSession::Wayland,
            true,
            true,
        ));
        assert!(!should_restore_portal_on_startup(
            false,
            LinuxDesktopSession::Wayland,
            true,
            false,
        ));
        assert!(!should_restore_portal_on_startup(
            false,
            LinuxDesktopSession::X11,
            true,
            true,
        ));
        assert!(!should_restore_portal_on_startup(
            true,
            LinuxDesktopSession::Wayland,
            true,
            true,
        ));

        assert_eq!(
            capture_portal_resume(true, true, true),
            CapturePortalResume::PassiveRestore
        );
        assert_eq!(
            capture_portal_resume(true, true, false),
            CapturePortalResume::NeedsReauthorization
        );
        assert_eq!(
            capture_portal_resume(true, false, true),
            CapturePortalResume::None
        );
        assert_eq!(
            capture_portal_resume(false, true, true),
            CapturePortalResume::None
        );
    }

    #[test]
    fn binding_change_after_spawn_before_execute_cancels_restore_and_marks_reauth() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("linux-global-shortcuts-enabled");
        std::fs::write(&marker, b"").unwrap();
        let deps = test_deps(dir.path());
        let stop = Arc::new(AtomicBool::new(false));
        let prefs = deps.backend.get_preferences();
        let mut hold_prefs = prefs.clone();
        hold_prefs.hotkey.mode = if prefs.hotkey.mode == HotkeyMode::Toggle {
            HotkeyMode::Hold
        } else {
            HotkeyMode::Toggle
        };
        let mut rebound = prefs.clone();
        rebound.dictation_hotkey = ShortcutBinding {
            primary: "F13".into(),
            modifiers: vec![],
        };

        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let mut portal = PortalRestore::new(
            &deps,
            LinuxDesktopSession::Wayland,
            true,
            marker.clone(),
            &stop,
        );
        portal.start_if_eligible_inner(
            &prefs,
            Some(Box::new(move || {
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
            })),
        );
        entered_rx
            .recv_timeout(Duration::from_secs(3))
            .expect("restore worker thread entered pre-execute barrier");

        assert_eq!(deps.global.status()["authorizing"], true);
        assert_eq!(deps.global.status()["enabled"], false);
        assert!(deps.global.matches_preferences(&prefs));
        assert!(deps.global.matches_preferences(&hold_prefs));
        assert!(!deps.global.matches_preferences(&rebound));
        // A second restore attempt while already reserved must not start a duplicate task.
        portal.start_if_eligible(&prefs);
        assert!(deps.global.enable(&prefs).is_err());

        // Binding update arrives while the spawned thread has not yet entered execute().
        portal.on_bindings_changed(&rebound);

        assert_eq!(deps.global.status()["authorizing"], false);
        assert_eq!(deps.global.status()["enabled"], false);
        assert_eq!(deps.global.status()["reauthorizationRequired"], true);
        let platform_state = LinuxPlatformState {
            headless: false,
            global_shortcuts: Some(Arc::clone(&deps.global)),
            discovery: deps.discovery.clone(),
            ..Default::default()
        };
        let matrix = platform_state.matrix();
        assert_eq!(matrix["hotkeys"]["globalShortcuts"]["restoring"], false);
        assert_eq!(
            matrix["hotkeys"]["globalShortcuts"]["reauthorizationRequired"],
            true
        );

        // Unblock the stale restore thread; it must exit without claiming ownership.
        release_tx.send(()).unwrap();
        portal.cancel();
        assert_eq!(deps.global.status()["enabled"], false);
        assert_eq!(deps.global.status()["authorizing"], false);
        assert_eq!(deps.global.status()["reauthorizationRequired"], true);
        assert_eq!(
            platform_state.hotkey_status().state,
            HotkeyStatusState::Failed
        );
    }

    #[test]
    fn binding_change_without_portal_never_marks_reauth_and_capture_change_marks_both() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("linux-global-shortcuts-enabled");
        let deps = test_deps(dir.path());
        let stop = Arc::new(AtomicBool::new(false));
        let mut rebound = deps.backend.get_preferences();
        rebound.dictation_hotkey = ShortcutBinding {
            primary: "F14".into(),
            modifiers: vec![],
        };

        let mut portal = PortalRestore::new(
            &deps,
            LinuxDesktopSession::Wayland,
            true,
            marker.clone(),
            &stop,
        );
        portal.on_bindings_changed(&rebound);
        assert_eq!(deps.global.status()["reauthorizationRequired"], false);
        let platform_state = LinuxPlatformState {
            headless: false,
            global_shortcuts: Some(Arc::clone(&deps.global)),
            discovery: deps.discovery.clone(),
            ..Default::default()
        };
        assert_eq!(
            platform_state.matrix()["hotkeys"]["globalShortcuts"]["reauthorizationRequired"],
            false
        );

        // When portal was active before capture and bindings changed, both GlobalShortcuts
        // status and discovery diagnostics must report reauthorizationRequired.
        std::fs::write(&marker, b"").unwrap();
        portal.resume_after_capture(true, false, &rebound);
        assert_eq!(deps.global.status()["reauthorizationRequired"], true);
        assert_eq!(
            platform_state.matrix()["hotkeys"]["globalShortcuts"]["reauthorizationRequired"],
            true
        );

        std::fs::remove_file(&marker).unwrap();
        portal.clear_stale_reauth();
        // GlobalShortcuts keeps its last_error until re-enabled, while discovery clears
        // its own runtime reauth flag once the marker is removed.
        assert_eq!(
            platform_state.matrix()["hotkeys"]["globalShortcuts"]["restoring"],
            false
        );
    }

    #[test]
    fn on_bindings_changed_retires_running_task_without_blocking_and_capture_reaps_it() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("linux-global-shortcuts-enabled");
        std::fs::write(&marker, b"").unwrap();
        let deps = test_deps(dir.path());
        let stop = Arc::new(AtomicBool::new(false));
        let prefs = deps.backend.get_preferences();
        let mut rebound = prefs.clone();
        rebound.dictation_hotkey = ShortcutBinding {
            primary: "F15".into(),
            modifiers: vec![],
        };

        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let mut portal =
            PortalRestore::new(&deps, LinuxDesktopSession::Wayland, true, marker, &stop);
        portal.start_if_eligible_inner(
            &prefs,
            Some(Box::new(move || {
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
            })),
        );
        entered_rx
            .recv_timeout(Duration::from_secs(3))
            .expect("restore worker thread reached barrier");

        // Must return immediately without blocking on the paused thread.
        portal.on_bindings_changed(&rebound);
        assert!(portal.task.is_none());
        assert_eq!(portal.retired_tasks.len(), 1);
        assert_eq!(deps.global.status()["reauthorizationRequired"], true);

        // Unblock the retired thread and verify cancel_for_capture joins it
        // without reporting an active restore to resume.
        let unblocker = std::thread::spawn(move || {
            release_tx.send(()).unwrap();
        });
        assert!(!portal.cancel_for_capture());
        unblocker.join().unwrap();
        assert!(portal.retired_tasks.is_empty());
        assert_eq!(deps.global.status()["enabled"], false);
        assert_eq!(deps.global.status()["reauthorizationRequired"], true);
    }
}
