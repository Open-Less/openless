//! Watcher lifecycle. Every asynchronous reply is matched to the
//! registration attempt and bus owner that issued it.
use super::*;

#[cfg(target_os = "linux")]
pub(super) mod transport;

#[cfg(target_os = "linux")]
const DBUS_NAME_FLAG_DO_NOT_QUEUE: u32 = 4;
const REQUEST_NAME_PRIMARY_OWNER: u32 = 1;
const REQUEST_NAME_EXISTS: u32 = 3;
const REQUEST_NAME_ALREADY_OWNER: u32 = 4;
const MAX_NAME_ATTEMPTS: u32 = 16;
#[cfg(target_os = "linux")]
const PROCESS_INTERVAL: Duration = Duration::from_millis(50);
const REGISTRATION_TIMEOUT: Duration = Duration::from_secs(3);
const INITIAL_RETRY_DELAY: Duration = Duration::from_millis(500);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(5);

fn service_name_for(pid: u32, instance_id: u32) -> String {
    format!("org.kde.StatusNotifierItem-{pid}-{instance_id}")
}

fn registered_items_contains(
    items: &[String],
    service_name: &str,
    unique_name: Option<&str>,
) -> bool {
    let matches_bus_name = |entry: &str, bus_name: &str| {
        entry == bus_name
            || entry
                .strip_prefix(bus_name)
                .is_some_and(|rest| rest.starts_with('/'))
    };
    items.iter().any(|entry| {
        matches_bus_name(entry, service_name)
            || unique_name.is_some_and(|unique| matches_bus_name(entry, unique))
    })
}

#[derive(Debug, PartialEq, Eq)]
enum RegistrationAction {
    None,
    RequestName(String),
    InstallMatches(String),
    GetNameOwner,
    Register(String),
    CheckRegisteredItems(String),
    Reconnect,
}

#[derive(Debug)]
enum PendingCall {
    RequestName {
        serial: u32,
        deadline: Instant,
    },
    AddMatch {
        serials: Vec<u32>,
        deadline: Instant,
    },
    GetNameOwner {
        serial: u32,
        deadline: Instant,
    },
    Register {
        owner: String,
        serial: u32,
        deadline: Instant,
    },
    CheckRegisteredItems {
        owner: String,
        serial: u32,
        deadline: Instant,
    },
}

impl PendingCall {
    fn deadline(&self) -> Instant {
        match self {
            Self::RequestName { deadline, .. }
            | Self::AddMatch { deadline, .. }
            | Self::GetNameOwner { deadline, .. }
            | Self::Register { deadline, .. }
            | Self::CheckRegisteredItems { deadline, .. } => *deadline,
        }
    }
}

#[derive(Debug)]
struct RegistrationState {
    pid: u32,
    instance_id: u32,
    service_name: String,
    unique_name: Option<String>,
    name_owned: bool,
    name_attempts: u32,
    matches_installed: bool,
    watcher_owner: Option<String>,
    registered_owner: Option<String>,
    pending: Option<PendingCall>,
    retry_at: Option<Instant>,
    retry_delay: Duration,
}

impl RegistrationState {
    fn new(pid: u32, instance_id: u32) -> Self {
        Self {
            pid,
            instance_id,
            service_name: service_name_for(pid, instance_id),
            unique_name: None,
            name_owned: false,
            name_attempts: 0,
            matches_installed: false,
            watcher_owner: None,
            registered_owner: None,
            pending: None,
            retry_at: None,
            retry_delay: INITIAL_RETRY_DELAY,
        }
    }

    fn is_registered(&self) -> bool {
        self.name_owned && self.registered_owner.is_some()
    }

    fn reset_for_session(&mut self, unique_name: Option<String>) -> RegistrationAction {
        self.unique_name = unique_name;
        self.name_owned = false;
        self.name_attempts = 0;
        self.matches_installed = false;
        self.watcher_owner = None;
        self.registered_owner = None;
        self.pending = None;
        self.retry_at = None;
        self.retry_delay = INITIAL_RETRY_DELAY;
        RegistrationAction::RequestName(self.service_name.clone())
    }

    fn mark_request_name_sent(&mut self, serial: u32, now: Instant) {
        self.pending = Some(PendingCall::RequestName {
            serial,
            deadline: now + REGISTRATION_TIMEOUT,
        });
    }

    fn mark_add_matches_sent(&mut self, serials: Vec<u32>, now: Instant) {
        self.pending = Some(PendingCall::AddMatch {
            serials,
            deadline: now + REGISTRATION_TIMEOUT,
        });
    }

    fn mark_get_name_owner_sent(&mut self, serial: u32, now: Instant) {
        self.pending = Some(PendingCall::GetNameOwner {
            serial,
            deadline: now + REGISTRATION_TIMEOUT,
        });
    }

    fn mark_register_sent(&mut self, owner: String, serial: u32, now: Instant) {
        self.pending = Some(PendingCall::Register {
            owner,
            serial,
            deadline: now + REGISTRATION_TIMEOUT,
        });
    }

    fn mark_check_items_sent(&mut self, owner: String, serial: u32, now: Instant) {
        self.pending = Some(PendingCall::CheckRegisteredItems {
            owner,
            serial,
            deadline: now + REGISTRATION_TIMEOUT,
        });
    }

    fn schedule_retry(&mut self, now: Instant) {
        self.retry_at = Some(now + self.retry_delay);
        self.retry_delay = self.retry_delay.saturating_mul(2).min(MAX_RETRY_DELAY);
    }

    fn on_reply_request_name(
        &mut self,
        serial: u32,
        result: Result<u32, Option<&str>>,
    ) -> RegistrationAction {
        if !matches!(
            self.pending,
            Some(PendingCall::RequestName { serial: expected, .. }) if expected == serial
        ) {
            return RegistrationAction::None;
        }
        self.pending = None;
        match result {
            Ok(REQUEST_NAME_PRIMARY_OWNER | REQUEST_NAME_ALREADY_OWNER) => {
                self.name_owned = true;
                self.name_attempts = 0;
                self.retry_delay = INITIAL_RETRY_DELAY;
                RegistrationAction::InstallMatches(self.service_name.clone())
            }
            Ok(REQUEST_NAME_EXISTS) if self.name_attempts + 1 < MAX_NAME_ATTEMPTS => {
                self.name_attempts += 1;
                self.instance_id = self.instance_id.wrapping_add(1).max(1);
                self.service_name = service_name_for(self.pid, self.instance_id);
                RegistrationAction::RequestName(self.service_name.clone())
            }
            _ => RegistrationAction::Reconnect,
        }
    }

    fn on_reply_add_match(&mut self, serial: u32, ok: bool) -> RegistrationAction {
        let done = match self.pending.as_mut() {
            Some(PendingCall::AddMatch { serials, .. }) => {
                let Some(pos) = serials.iter().position(|candidate| *candidate == serial) else {
                    return RegistrationAction::None;
                };
                serials.swap_remove(pos);
                serials.is_empty()
            }
            _ => return RegistrationAction::None,
        };
        if !ok {
            self.pending = None;
            return RegistrationAction::Reconnect;
        }
        if done {
            self.pending = None;
            self.matches_installed = true;
            self.retry_delay = INITIAL_RETRY_DELAY;
            return RegistrationAction::GetNameOwner;
        }
        RegistrationAction::None
    }

    fn on_reply_get_name_owner(
        &mut self,
        serial: u32,
        result: Result<String, Option<&str>>,
        now: Instant,
    ) -> RegistrationAction {
        if !matches!(
            self.pending,
            Some(PendingCall::GetNameOwner { serial: expected, .. }) if expected == serial
        ) {
            return RegistrationAction::None;
        }
        self.pending = None;
        match result {
            Ok(owner) if !owner.is_empty() => {
                self.watcher_owner = Some(owner.clone());
                self.retry_at = None;
                self.retry_delay = INITIAL_RETRY_DELAY;
                if self.registered_owner.as_deref() == Some(owner.as_str()) {
                    RegistrationAction::None
                } else {
                    RegistrationAction::Register(owner)
                }
            }
            Ok(_) => {
                self.watcher_owner = None;
                self.registered_owner = None;
                self.retry_at = None;
                self.retry_delay = INITIAL_RETRY_DELAY;
                RegistrationAction::None
            }
            Err(Some("org.freedesktop.DBus.Error.NameHasNoOwner")) => {
                self.watcher_owner = None;
                self.registered_owner = None;
                self.retry_at = None;
                self.retry_delay = INITIAL_RETRY_DELAY;
                RegistrationAction::None
            }
            Err(_) => {
                self.schedule_retry(now);
                RegistrationAction::None
            }
        }
    }

    fn on_reply_register(
        &mut self,
        serial: u32,
        result: Result<(), Option<&str>>,
        now: Instant,
    ) -> RegistrationAction {
        let owner = match &self.pending {
            Some(PendingCall::Register {
                owner,
                serial: expected,
                ..
            }) if *expected == serial => owner.clone(),
            _ => return RegistrationAction::None,
        };
        self.pending = None;
        if self.watcher_owner.as_deref() != Some(owner.as_str()) {
            return RegistrationAction::None;
        }
        match result {
            Ok(()) => {
                self.registered_owner = Some(owner);
                self.retry_at = None;
                self.retry_delay = INITIAL_RETRY_DELAY;
            }
            Err(Some(
                "org.freedesktop.DBus.Error.ServiceUnknown"
                | "org.freedesktop.DBus.Error.NameHasNoOwner",
            )) => {
                self.registered_owner = None;
                self.watcher_owner = None;
                self.retry_delay = INITIAL_RETRY_DELAY;
                self.retry_at = Some(now + INITIAL_RETRY_DELAY);
            }
            Err(_) => {
                self.registered_owner = None;
                self.schedule_retry(now);
            }
        }
        RegistrationAction::None
    }

    fn on_reply_check_items(
        &mut self,
        serial: u32,
        result: Result<Vec<String>, Option<&str>>,
        now: Instant,
    ) -> RegistrationAction {
        let owner = match &self.pending {
            Some(PendingCall::CheckRegisteredItems {
                owner,
                serial: expected,
                ..
            }) if *expected == serial => owner.clone(),
            _ => return RegistrationAction::None,
        };
        self.pending = None;
        if self.watcher_owner.as_deref() != Some(owner.as_str()) {
            return RegistrationAction::None;
        }
        match result {
            Ok(items) => {
                if registered_items_contains(
                    &items,
                    &self.service_name,
                    self.unique_name.as_deref(),
                ) {
                    RegistrationAction::None
                } else {
                    self.registered_owner = None;
                    self.retry_at = None;
                    self.retry_delay = INITIAL_RETRY_DELAY;
                    RegistrationAction::Register(owner)
                }
            }
            Err(Some(
                "org.freedesktop.DBus.Error.ServiceUnknown"
                | "org.freedesktop.DBus.Error.NameHasNoOwner",
            )) => {
                self.registered_owner = None;
                self.watcher_owner = None;
                self.retry_delay = INITIAL_RETRY_DELAY;
                self.retry_at = Some(now + INITIAL_RETRY_DELAY);
                RegistrationAction::None
            }
            Err(_) => RegistrationAction::None,
        }
    }

    fn on_watcher_owner_changed(&mut self, new_owner: Option<String>) -> RegistrationAction {
        match new_owner {
            None => {
                self.watcher_owner = None;
                self.registered_owner = None;
                self.retry_at = None;
                self.retry_delay = INITIAL_RETRY_DELAY;
                if matches!(
                    self.pending,
                    Some(
                        PendingCall::GetNameOwner { .. }
                            | PendingCall::Register { .. }
                            | PendingCall::CheckRegisteredItems { .. }
                    )
                ) {
                    self.pending = None;
                }
                RegistrationAction::None
            }
            Some(owner) => {
                if !self.matches_installed {
                    self.watcher_owner = Some(owner);
                    return RegistrationAction::None;
                }
                if self.registered_owner.as_deref() == Some(owner.as_str()) {
                    return RegistrationAction::None;
                }
                if matches!(
                    &self.pending,
                    Some(PendingCall::Register { owner: current, .. }) if current == &owner
                ) {
                    return RegistrationAction::None;
                }
                if self.watcher_owner.as_deref() != Some(owner.as_str()) {
                    self.retry_delay = INITIAL_RETRY_DELAY;
                }
                self.watcher_owner = Some(owner.clone());
                self.registered_owner = None;
                self.retry_at = None;
                self.pending = None;
                RegistrationAction::Register(owner)
            }
        }
    }

    fn on_host_registered(&mut self, sender: Option<&str>) -> RegistrationAction {
        if !self.matches_installed || self.pending.is_some() {
            return RegistrationAction::None;
        }
        if let Some(owner) = self.registered_owner.clone() {
            if sender.is_some_and(|value| value != owner) {
                return RegistrationAction::None;
            }
            return RegistrationAction::CheckRegisteredItems(owner);
        }
        if let Some(owner) = self.watcher_owner.clone() {
            self.retry_at = None;
            return RegistrationAction::Register(owner);
        }
        RegistrationAction::GetNameOwner
    }

    fn on_name_lost(&mut self, name: &str) -> RegistrationAction {
        if self.name_owned && name == self.service_name {
            self.name_owned = false;
            self.registered_owner = None;
            self.matches_installed = false;
            self.pending = None;
            self.retry_at = None;
            return RegistrationAction::Reconnect;
        }
        RegistrationAction::None
    }

    fn on_tick(&mut self, now: Instant) -> RegistrationAction {
        if let Some(pending) = self.pending.as_ref() {
            if now < pending.deadline() {
                return RegistrationAction::None;
            }
            match self.pending.take() {
                Some(PendingCall::RequestName { .. } | PendingCall::AddMatch { .. }) => {
                    return RegistrationAction::Reconnect;
                }
                Some(PendingCall::GetNameOwner { .. }) => {
                    self.schedule_retry(now);
                    return RegistrationAction::None;
                }
                Some(PendingCall::Register { .. }) => {
                    self.registered_owner = None;
                    self.schedule_retry(now);
                    return RegistrationAction::None;
                }
                Some(PendingCall::CheckRegisteredItems { .. }) | None => {
                    return RegistrationAction::None;
                }
            }
        }
        if self.matches_installed {
            if let Some(retry_at) = self.retry_at {
                if now >= retry_at {
                    self.retry_at = None;
                    return match self.watcher_owner.clone() {
                        Some(owner) => RegistrationAction::Register(owner),
                        None => RegistrationAction::GetNameOwner,
                    };
                }
            }
        }
        RegistrationAction::None
    }

    fn poll_timeout(&self, now: Instant, max_wait: Duration) -> Duration {
        let mut timeout = max_wait;
        if let Some(pending) = self.pending.as_ref() {
            timeout = timeout.min(pending.deadline().saturating_duration_since(now));
        }
        if let Some(retry_at) = self.retry_at {
            timeout = timeout.min(retry_at.saturating_duration_since(now));
        }
        timeout
    }
}

#[cfg(test)]
mod tests;
