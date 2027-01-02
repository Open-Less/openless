use crate::model::*;
use openless_values::{BoxFuture, BoxStream, LocationId, MonotonicTick, Revision, WallTimestamp};

/// Retry safely after interruption. Never alter legacy data or overwrite migrated records.
pub trait Migration: Send + Sync {
    fn migrate(&self) -> BoxFuture<'_, Result<MigrationReport, MigrationError>>;
}

pub trait PreferenceStore: Send + Sync {
    fn guide_checkpoint(&self) -> BoxFuture<'_, Result<Vec<u8>, PreferenceError>>;
    /// Advance the durable checkpoint and coarse onboarding stage atomically.
    fn save_guide(
        &self,
        expected: Revision,
        settings: Preferences,
        checkpoint: Vec<u8>,
    ) -> BoxFuture<'_, Result<Revision, PreferenceError>>;
    fn load(&self) -> BoxFuture<'_, Result<Option<SavedPreferences>, PreferenceError>>;
    /// Compare and write atomically. None requires an empty store.
    fn save(
        &self,
        expected: Option<Revision>,
        settings: Preferences,
    ) -> BoxFuture<'_, Result<Revision, PreferenceError>>;
}

pub trait Clock: Send + Sync {
    fn monotonic(&self) -> MonotonicTick;
    fn wall_time(&self) -> WallTimestamp;

    /// One-based Gregorian ordinal in the device calendar. Hosts without a
    /// local time zone use UTC. Unix day zero was Gregorian day 719163.
    fn local_day(&self) -> i32 {
        let days = self.wall_time().0.div_euclid(86_400_000) + 719_163;
        days.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    }

    fn sleep_until(&self, deadline: MonotonicTick) -> BoxFuture<'_, ()>;
}

pub trait PermissionManager: Send + Sync {
    fn status(
        &self,
        permission: Permission,
    ) -> BoxFuture<'_, Result<PermissionStatus, PlatformError>>;
    fn request(
        &self,
        permission: Permission,
    ) -> BoxFuture<'_, Result<PermissionStatus, PlatformError>>;
}

pub trait DirectoryLayout: Send + Sync {
    fn locate(&self, directory: Directory) -> BoxFuture<'_, Result<LocationId, PlatformError>>;
}

pub trait StartupRegistration: Send + Sync {
    fn status(&self) -> BoxFuture<'_, Result<RegistrationStatus, PlatformError>>;
    fn set_enabled(
        &self,
        enabled: bool,
    ) -> BoxFuture<'_, Result<RegistrationStatus, PlatformError>>;
}

pub trait ApplicationIdentity: Send + Sync {
    fn inspect(&self) -> BoxFuture<'_, Result<AppIdentity, PlatformError>>;
}

pub trait WindowControl: Send + Sync {
    fn perform(
        &self,
        window: Window,
        action: WindowAction,
    ) -> BoxFuture<'_, Result<(), PlatformError>>;
}

pub trait TrayControl: Send + Sync {
    fn set_state(&self, state: TrayState) -> BoxFuture<'_, Result<(), PlatformError>>;
    fn actions(&self) -> BoxStream<'static, Result<CliIntent, PlatformError>>;
}

pub trait NotificationSink: Send + Sync {
    fn notify(&self, notification: Notification) -> BoxFuture<'_, Result<(), PlatformError>>;
}

pub trait InstanceControl: Send + Sync {
    /// Acquire primary ownership or deliver the intent to the existing instance.
    fn claim_or_forward(
        &self,
        intent: CliIntent,
    ) -> BoxFuture<'_, Result<InstanceRole, PlatformError>>;
    fn forwarded(&self) -> BoxStream<'static, Result<CliIntent, PlatformError>>;
}

pub trait UpdateSource: Send + Sync {
    fn latest(
        &self,
        channel: UpdateChannel,
    ) -> BoxFuture<'_, Result<Option<SignedUpdate>, UpdateError>>;
}

pub trait UpdateInstaller: Send + Sync {
    /// Check trusted signature, compatibility and rollback policy on the exact bytes installed.
    fn verify_and_install(
        &self,
        update: SignedUpdate,
        channel: UpdateChannel,
    ) -> BoxFuture<'_, Result<(), UpdateError>>;
}
