use super::dispatch::EventDispatcher;
use super::ownership::{AdapterSource, HotkeyRouter};
use super::LinuxBindingSignature;
use openless_core::UserPreferences;
use openless_linux_host::{
    Fcitx5HotkeyApplyStatus, Fcitx5HotkeyListener, LinuxDiscovery, LinuxHotkeyEvent,
    X11HotkeyListener,
};
use std::time::{Duration, Instant};

const IDLE_PARK_TIMEOUT: Duration = Duration::from_secs(2);
const FCITX_ADDON_BACKOFF: [Duration; 5] = [
    Duration::from_millis(250),
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
];
const FCITX_ERROR_BACKOFF: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
];
const RECONNECT_BACKOFF: [Duration; 3] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
];

#[derive(Debug, Default)]
struct RetryBackoff {
    next_at: Option<Instant>,
    attempt: usize,
}

impl RetryBackoff {
    fn schedule(&mut self, now: Instant, steps: &[Duration]) {
        if let Some(&delay) = steps.get(self.attempt).or_else(|| steps.last()) {
            self.next_at = Some(now + delay);
            self.attempt = self.attempt.saturating_add(1);
        }
    }

    fn clear(&mut self) {
        self.next_at = None;
        self.attempt = 0;
    }

    fn is_due(&self, now: Instant) -> bool {
        self.next_at.is_some_and(|deadline| now >= deadline)
    }

    fn deadline(&self) -> Option<Instant> {
        self.next_at
    }
}

fn compute_park_timeout(now: Instant, deadlines: &[Option<Instant>]) -> Duration {
    deadlines
        .iter()
        .flatten()
        .min()
        .map_or(IDLE_PARK_TIMEOUT, |deadline| {
            deadline
                .saturating_duration_since(now)
                .min(IDLE_PARK_TIMEOUT)
        })
}

struct Fcitx5State {
    listener: Option<Fcitx5HotkeyListener>,
    listener_retry: RetryBackoff,
    register_retry: RetryBackoff,
    last_owner_gen: u64,
    applied_owner: Option<String>,
    applied_plugin_gen: u64,
    needs_reapply: bool,
    enter_finish: bool,
}

impl Fcitx5State {
    fn start(dbus_available: bool, discovery: &LinuxDiscovery) -> Self {
        let mut listener_retry = RetryBackoff::default();
        let listener = if dbus_available {
            match Fcitx5HotkeyListener::start() {
                Ok(listener) => {
                    listener.set_waker(std::thread::current());
                    Some(listener)
                }
                Err(error) => {
                    eprintln!("[linux] fcitx5 热键监听不可用：{error}");
                    discovery.set_fcitx5_failed("fcitx5_listener_unavailable", error.message);
                    listener_retry.schedule(Instant::now(), &RECONNECT_BACKOFF);
                    None
                }
            }
        } else {
            discovery.set_fcitx5_inactive();
            None
        };
        Self {
            listener,
            listener_retry,
            register_retry: RetryBackoff::default(),
            last_owner_gen: u64::MAX,
            applied_owner: None,
            applied_plugin_gen: 0,
            needs_reapply: false,
            enter_finish: false,
        }
    }

    fn has_owner(&self) -> bool {
        self.listener
            .as_ref()
            .and_then(Fcitx5HotkeyListener::current_owner)
            .is_some()
    }

    fn mark_bindings_changed(&mut self) {
        if self.has_owner() {
            self.needs_reapply = true;
            self.register_retry.clear();
        }
    }
}

#[derive(Default)]
struct X11State {
    listener: Option<X11HotkeyListener>,
    retry: RetryBackoff,
    logged_enabled: bool,
}

pub(super) enum DrainStatus {
    Complete,
    OwnerChanged,
}

pub(super) struct AdapterConnections<'a> {
    dbus_available: bool,
    can_use_x11: bool,
    discovery: &'a LinuxDiscovery,
    text_access: &'a std::sync::Arc<openless_linux_host::TextAccess>,
    fcitx: Fcitx5State,
    x11: X11State,
}

impl<'a> AdapterConnections<'a> {
    pub(super) fn start(
        dbus_available: bool,
        can_use_x11: bool,
        discovery: &'a LinuxDiscovery,
        text_access: &'a std::sync::Arc<openless_linux_host::TextAccess>,
    ) -> Self {
        Self {
            dbus_available,
            can_use_x11,
            discovery,
            text_access,
            fcitx: Fcitx5State::start(dbus_available, discovery),
            x11: X11State::default(),
        }
    }

    pub(super) fn sync_preferences(&mut self, prefs: &UserPreferences) {
        self.fcitx.mark_bindings_changed();
        if let Some(x11) = &self.x11.listener {
            x11.sync_preferences(prefs);
        }
    }

    pub(super) fn sync_enter_finish(&mut self, active: bool) {
        if self.fcitx.applied_owner.is_some() {
            if self.fcitx.enter_finish != active {
                if let Err(error) = openless_linux_host::fcitx5_set_recording_enter_finish(active) {
                    log::debug!("[fcitx] SetRecordingEnterFinish({active}) failed: {error}");
                }
                self.fcitx.enter_finish = active;
            }
            if let Some(x11) = &self.x11.listener {
                x11.set_enter_finish_active(false);
            }
        } else {
            self.fcitx.enter_finish = false;
            if let Some(x11) = &self.x11.listener {
                x11.set_enter_finish_active(active);
            }
        }
    }

    pub(super) fn fcitx_has_owner(&self) -> bool {
        self.fcitx.has_owner()
    }

    pub(super) fn fcitx_active(&self) -> bool {
        self.fcitx.applied_owner.is_some()
    }

    pub(super) fn x11_has_listener(&self) -> bool {
        self.x11.listener.is_some()
    }

    pub(super) fn x11_active(&self) -> bool {
        self.x11
            .listener
            .as_ref()
            .is_some_and(X11HotkeyListener::is_active)
    }

    pub(super) fn release_fcitx_and_drain(&self) {
        if let Some(l) = &self.fcitx.listener {
            let _ = l.release_held();
            l.drain(|_| {});
        }
    }

    pub(super) fn drain_fcitx_discard(&self) {
        if let Some(l) = &self.fcitx.listener {
            l.drain(|_| {});
        }
    }

    pub(super) fn stop_x11_for_capture(&mut self) {
        drop(self.x11.listener.take());
        self.discovery.set_x11_inactive();
    }

    pub(super) fn finish_capture(&mut self, bindings_changed: bool) {
        if bindings_changed {
            self.fcitx.mark_bindings_changed();
        }
        self.x11.retry.clear();
    }

    pub(super) fn reconcile(
        &mut self,
        now: Instant,
        prefs: &UserPreferences,
        bindings: &LinuxBindingSignature,
        router: &mut HotkeyRouter,
        dispatcher: &mut EventDispatcher<'_>,
    ) {
        self.reconcile_fcitx(now, prefs, bindings, router, dispatcher);
        self.reconcile_x11(now, prefs, router, dispatcher);
    }

    fn reconcile_fcitx(
        &mut self,
        now: Instant,
        prefs: &UserPreferences,
        bindings: &LinuxBindingSignature,
        router: &mut HotkeyRouter,
        dispatcher: &mut EventDispatcher<'_>,
    ) {
        // Handle Fcitx5 listener transport errors and bounded reconnect.
        if let Some(err) = self
            .fcitx
            .listener
            .as_ref()
            .and_then(Fcitx5HotkeyListener::take_error)
        {
            eprintln!("[linux] fcitx5 热键监听断开，保留桌面快捷键服务");
            drop(self.fcitx.listener.take());
            dispatcher.dispatch_all(router.release_held_for(AdapterSource::Fcitx5, Instant::now()));
            dispatcher.clear_translation_arm();
            self.fcitx.applied_owner = None;
            self.fcitx.enter_finish = false;
            self.fcitx.last_owner_gen = u64::MAX;
            self.fcitx.needs_reapply = false;
            self.fcitx.register_retry.clear();
            self.discovery
                .set_fcitx5_failed("fcitx5_listener_lost", err.message);
            if self.dbus_available {
                self.fcitx.listener_retry.schedule(now, &RECONNECT_BACKOFF);
            }
        }

        if self.fcitx.listener.is_none()
            && self.dbus_available
            && self.fcitx.listener_retry.is_due(now)
        {
            match Fcitx5HotkeyListener::start() {
                Ok(new_listener) => {
                    new_listener.set_waker(std::thread::current());
                    eprintln!("[linux] fcitx5 热键监听已重新连接");
                    self.fcitx.listener = Some(new_listener);
                    self.fcitx.listener_retry.clear();
                    self.fcitx.last_owner_gen = u64::MAX;
                }
                Err(error) => {
                    eprintln!("[linux] fcitx5 热键重连失败：{error}");
                    self.discovery
                        .set_fcitx5_failed("fcitx5_listener_unavailable", error.message);
                    self.fcitx.listener_retry.schedule(now, &RECONNECT_BACKOFF);
                }
            }
        }

        // Event-driven Fcitx5 owner & addon registration sync (immediate on startup & owner change).
        let Some(l) = &self.fcitx.listener else {
            return;
        };
        let owner_gen = l.owner_generation();
        let owner = l.current_owner();
        if owner_gen != self.fcitx.last_owner_gen {
            self.fcitx.last_owner_gen = owner_gen;
            if self.fcitx.applied_owner.take().is_some() {
                self.fcitx.enter_finish = false;
                // The listener already released the old generation. Do not
                // clear a new owner's press that arrived in the same batch.
                dispatcher
                    .dispatch_all(router.release_held_for(AdapterSource::Fcitx5, Instant::now()));
                dispatcher.clear_translation_arm();
            }
            self.fcitx.register_retry.clear();
            if owner.is_some() {
                self.fcitx.needs_reapply = true;
                self.discovery.set_fcitx5_starting();
            } else {
                self.fcitx.needs_reapply = false;
                self.discovery.set_fcitx5_inactive();
            }
        }

        // Detect in-place addon unload observed by periodic desktop discovery.
        if self.fcitx.applied_owner.is_some()
            && self.fcitx.register_retry.deadline().is_none()
            && self.discovery.plugin_generation() != self.fcitx.applied_plugin_gen
            && self.discovery.plugin_hotkeys_ready() == Some(false)
        {
            self.fcitx.needs_reapply = true;
        }

        let should_apply_fcitx =
            owner.is_some() && (self.fcitx.needs_reapply || self.fcitx.register_retry.is_due(now));
        if should_apply_fcitx {
            self.fcitx.needs_reapply = false;
            match openless_linux_host::LinuxSettingsRuntime::reapply_hotkeys_status(prefs) {
                Ok(Fcitx5HotkeyApplyStatus::Applied {
                    skipped_optional_methods,
                }) => {
                    // A registration reply for a departed owner cannot authorize a handoff.
                    if l.owner_generation() != owner_gen || l.current_owner() != owner {
                        return;
                    }
                    let skipped = bindings.skipped_configured_methods(&skipped_optional_methods);
                    self.fcitx.register_retry.clear();
                    if let Some(x11) = self.x11.listener.take() {
                        // Discard unadmitted X11 presses. A stale key must not
                        // start a new recording just to cancel it at handoff.
                        dispatcher.dispatch_all(
                            router.release_held_for(AdapterSource::X11, Instant::now()),
                        );
                        drop(x11);
                        let _ = l.release_held();
                        l.drain(|_| {});
                    }
                    // X11 may already have disconnected. No worker remains
                    // to hand off text access or consume its retry deadline.
                    self.x11.retry.clear();
                    self.discovery.set_x11_inactive();
                    self.text_access.fcitx5_hotkeys_applied();
                    self.fcitx.applied_owner = owner;
                    self.fcitx.enter_finish = false;
                    self.fcitx.applied_plugin_gen = self.discovery.plugin_generation();
                    self.discovery.set_fcitx5_applied(skipped);
                }
                Ok(Fcitx5HotkeyApplyStatus::NotReady {
                    daemon_running,
                    loaded,
                    missing_members,
                }) => {
                    // A busy addon can miss one introspection deadline.
                    // Retry before withdrawing an otherwise live listener.
                    if self.fcitx.applied_owner.is_some() && self.fcitx.register_retry.attempt == 0
                    {
                        self.fcitx
                            .register_retry
                            .schedule(now, &FCITX_ADDON_BACKOFF);
                    } else {
                        if self.fcitx.applied_owner.take().is_some() {
                            self.fcitx.enter_finish = false;
                            let _ = l.release_held();
                            dispatcher.dispatch_all(
                                router.release_held_for(AdapterSource::Fcitx5, Instant::now()),
                            );
                        }
                        self.discovery.set_fcitx5_not_ready(
                            daemon_running,
                            loaded,
                            missing_members,
                        );
                        self.fcitx
                            .register_retry
                            .schedule(now, &FCITX_ADDON_BACKOFF);
                    }
                }
                Err(error) => {
                    log::warn!("[fcitx] hotkey registration failed: {:?}", error.code);
                    if self.fcitx.applied_owner.take().is_some() {
                        self.fcitx.enter_finish = false;
                        let _ = l.release_held();
                        dispatcher.dispatch_all(
                            router.release_held_for(AdapterSource::Fcitx5, Instant::now()),
                        );
                    }
                    self.discovery
                        .set_fcitx5_failed(format!("{:?}", error.code), error.message);
                    if error.code == openless_core::BackendErrorCode::Unsupported {
                        self.fcitx.register_retry.clear();
                    } else {
                        self.fcitx
                            .register_retry
                            .schedule(now, &FCITX_ERROR_BACKOFF);
                    }
                }
            }
        }
    }

    fn reconcile_x11(
        &mut self,
        now: Instant,
        prefs: &UserPreferences,
        router: &mut HotkeyRouter,
        dispatcher: &mut EventDispatcher<'_>,
    ) {
        // Reconcile X11 fallback listener (X11 desktop session only, mutually exclusive with Fcitx5).
        if let Some(x11) = &self.x11.listener {
            if !self.discovery.observe_x11(x11) {
                dispatcher
                    .dispatch_all(router.release_held_for(AdapterSource::X11, Instant::now()));
                drop(self.x11.listener.take());
                self.x11.retry.schedule(now, &RECONNECT_BACKOFF);
            }
        }

        if self.can_use_x11 && self.fcitx.applied_owner.is_none() {
            if self.x11.listener.is_none()
                && (self.x11.retry.deadline().is_none() || self.x11.retry.is_due(now))
            {
                if let Some(x11) =
                    X11HotkeyListener::start_if_applicable(prefs, false, self.text_access.clone())
                {
                    x11.set_waker(std::thread::current());
                    self.x11.retry.clear();
                    let still_connected = self.discovery.observe_x11(&x11);
                    if !self.x11.logged_enabled {
                        println!("[linux] X11 全局快捷键回退已启用（XGrabKey）");
                        self.x11.logged_enabled = true;
                    }
                    if still_connected {
                        self.x11.listener = Some(x11);
                    } else {
                        drop(x11);
                        self.x11.retry.schedule(now, &RECONNECT_BACKOFF);
                    }
                } else {
                    self.discovery.set_x11_failed(
                        "x11_unavailable",
                        "X11 global shortcut listener could not connect to the X display",
                        false,
                    );
                    self.x11.retry.schedule(now, &RECONNECT_BACKOFF);
                }
            }
        } else if self.x11.listener.is_some() {
            dispatcher.dispatch_all(router.release_held_for(AdapterSource::X11, Instant::now()));
            drop(self.x11.listener.take());
            self.discovery.set_x11_inactive();
            self.x11.retry.clear();
        } else if !self.can_use_x11 {
            self.discovery.set_x11_inactive();
        }
    }

    pub(super) fn drain_events(
        &self,
        mut dispatch: impl FnMut(AdapterSource, LinuxHotkeyEvent),
    ) -> DrainStatus {
        if let Some(x11) = &self.x11.listener {
            for event in x11.drain() {
                dispatch(AdapterSource::X11, event);
            }
        }
        if let Some(l) = &self.fcitx.listener {
            if l.owner_generation() != self.fcitx.last_owner_gen {
                return DrainStatus::OwnerChanged;
            }
            l.drain(|event| dispatch(AdapterSource::Fcitx5, event));
        }
        DrainStatus::Complete
    }

    pub(super) fn park_timeout(&self, now: Instant) -> Duration {
        compute_park_timeout(
            now,
            &[
                self.fcitx.listener_retry.deadline(),
                self.fcitx.register_retry.deadline(),
                self.x11.retry.deadline(),
            ],
        )
    }

    pub(super) fn shutdown(&mut self) {
        self.sync_enter_finish(false);
        drop(self.x11.listener.take());
        drop(self.fcitx.listener.take());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_backoff_and_park_timeout_are_bounded_without_magic_sentinels() {
        let now = Instant::now();
        let mut backoff = RetryBackoff::default();
        assert_eq!(backoff.deadline(), None);
        assert!(!backoff.is_due(now));
        assert_eq!(
            compute_park_timeout(now, &[backoff.deadline()]),
            IDLE_PARK_TIMEOUT
        );

        backoff.schedule(now, &FCITX_ADDON_BACKOFF);
        assert_eq!(backoff.deadline(), Some(now + Duration::from_millis(250)));
        assert_eq!(
            compute_park_timeout(now, &[backoff.deadline()]),
            Duration::from_millis(250)
        );
        assert!(backoff.is_due(now + Duration::from_millis(250)));

        backoff.clear();
        assert_eq!(backoff.deadline(), None);
        assert!(!backoff.is_due(now + Duration::from_secs(60)));
    }
}
