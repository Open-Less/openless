//! Desktop onboarding, progress persistence and permission recovery.
//! The desktop passes its own app version and bundled tutorial metadata.
mod session;
#[cfg(test)]
mod tests;

use crate::{
    shared_types::HotkeyStatusState, DesktopPlatform, OpenLessBackend, PermissionSnapshot,
    PermissionState as Permission,
};
use openless_application::desktop_files::{onboarding as read_state, update_onboarding};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use session::GuideMode;
pub use session::{
    multimodal, pipeline, pipeline_edits, GuideAction, GuideMove, GuideSession, GuideStep,
    RecoveryAction, SetupService,
};
use std::{collections::BTreeMap, path::Path, time::Duration};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tutorial {
    id: String,
    revision: u64,
    max_app_version: Option<String>,
}

impl Tutorial {
    fn due(&self, app_version: &str, data: &Value) -> bool {
        let supported = self.max_app_version.as_ref().is_none_or(|limit| {
            let max = semver::Version::parse(limit);
            let now = semver::Version::parse(app_version);
            matches!((now, max), (Ok(now), Ok(max)) if now <= max)
        });
        supported
            && data["tutorials"][&self.id]["revision"]
                .as_u64()
                .unwrap_or(0)
                < self.revision
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct Progress {
    version: u8,
    step: GuideStep,
    name: String,
    answers: BTreeMap<String, String>,
    finished: bool,
}

impl Default for Progress {
    fn default() -> Self {
        Self {
            version: 1,
            step: GuideStep::Welcome,
            name: String::new(),
            answers: BTreeMap::new(),
            finished: false,
        }
    }
}

impl Progress {
    fn sanitize(mut self) -> Option<Self> {
        if self.version != 1 {
            return None;
        }
        self.name = self.name.chars().take(GuideSession::NAME_LIMIT).collect();
        self.answers.retain(|k, v| {
            GuideStep::from_id(k).is_some() && matches!(v.as_str(), "done" | "later")
        });
        Some(self)
    }
}

#[derive(Default)]
pub struct Startup {
    finished: bool,
    dismissed: bool,
    progress: Option<Progress>,
    tutorial: bool,
    pub permissions: Option<PermissionSnapshot>,
    hotkey_failed: bool,
}

/// A dismissed guide permits silent startup, even though it was never finished.
pub fn onboarding_complete(root: &Path) -> bool {
    read_state(root).is_ok_and(|data| data["finished"] == true || data["dismissed"] == true)
}

/// The host holds the instance lock. Do not block guide saves on an OS call.
pub fn initialize_autostart(
    root: &Path,
    apply: impl FnOnce() -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    if read_state(root)?["autostartInitialized"] == true {
        return Ok(());
    }
    // Claim the attempt before the OS call. A full or unwritable record cannot
    // remember a denial, and two concurrent launchers must not both prompt.
    let mut claimed = false;
    update_onboarding(root, |data| {
        if data["autostartInitialized"] != true {
            data["autostartInitialized"] = true.into();
            claimed = true;
        }
    })?;
    if claimed {
        apply()?;
    }
    Ok(())
}

pub enum StartupAction {
    Proceed,
    Defer {
        startup: Startup,
        platform_ready: bool,
    },
    Open(GuideSession),
}

impl Startup {
    fn from_document(data: Value, tutorial: &Tutorial, version: &str) -> Self {
        Self {
            finished: data["finished"] == true,
            dismissed: data["dismissed"] == true,
            progress: serde_json::from_value::<Progress>(data["guideProgress"].clone())
                .ok()
                .and_then(Progress::sanitize),
            tutorial: tutorial.due(version, &data),
            ..Self::default()
        }
    }

    fn is_new(&self, configured: bool) -> bool {
        !self.finished && self.progress.as_ref().map_or(!configured, |p| !p.finished)
    }

    fn recovery_step(&self, check_accessibility: bool) -> Option<GuideStep> {
        let permissions = self.permissions.as_ref()?;
        if check_accessibility && !permitted(permissions.accessibility) {
            Some(GuideStep::Accessibility)
        } else if microphone_needed(permissions.microphone, self.finished) {
            Some(GuideStep::Microphone)
        } else {
            None
        }
    }

    fn needs_permission_gate(&self, configured: bool, check_accessibility: bool) -> bool {
        !self.dismissed
            && (self.is_new(configured) || self.recovery_step(check_accessibility).is_some())
    }

    pub fn needs_guide(&self, configured: bool, platform: DesktopPlatform) -> bool {
        !self.dismissed
            && (self.needs_permission_gate(configured, platform == DesktopPlatform::MacOs)
                || self.hotkey_failed
                || self.tutorial)
    }

    pub fn route(
        self,
        configured: bool,
        platform: DesktopPlatform,
        can_present: bool,
    ) -> StartupAction {
        if !self.needs_guide(configured, platform) {
            return StartupAction::Proceed;
        }
        let check_access = platform == DesktopPlatform::MacOs;
        if !can_present {
            return StartupAction::Defer {
                platform_ready: !self.needs_permission_gate(configured, check_access),
                startup: self,
            };
        }
        let (step, mode) = if self.is_new(configured) {
            (None, GuideMode::Full)
        } else if self.hotkey_failed {
            (Some(GuideStep::Shortcut), GuideMode::Full)
        } else if let Some(step) = self.recovery_step(check_access) {
            (
                Some(step),
                GuideMode::Recovery {
                    finished: self.finished,
                },
            )
        } else {
            (Some(GuideStep::TutorialShortcut), GuideMode::Tutorial)
        };
        let mut progress = self.progress.unwrap_or_default();
        if let Some(step) = step {
            progress.step = step;
        }
        progress.finished = false;
        StartupAction::Open(GuideSession { progress, mode })
    }

    /// A grant arriving while startup is deferred supersedes the original check.
    pub fn reconcile_live_permissions(
        &mut self,
        configured: bool,
        platform: DesktopPlatform,
        microphone: Option<Permission>,
        accessibility: Option<Permission>,
    ) -> bool {
        if let Some(snapshot) = self.permissions.as_mut() {
            if let Some(mic) = microphone {
                snapshot.microphone = mic;
            }
            if let Some(access) = accessibility {
                snapshot.accessibility = access;
            }
        } else if let (Some(microphone), Some(accessibility)) = (microphone, accessibility) {
            self.permissions = Some(PermissionSnapshot {
                microphone,
                accessibility,
            });
        }
        !self.is_new(configured)
            && !self.needs_permission_gate(configured, platform == DesktopPlatform::MacOs)
    }
}

impl OpenLessBackend {
    pub async fn check_guide_service(
        &self,
        service: SetupService,
    ) -> Result<Option<crate::shared_types::CredentialsStatus>, crate::BackendError> {
        let status = self.get_credentials_status().await?;
        Ok(service.ready(&status).then_some(status))
    }

    pub fn startup_guide_fallback(&self, configured: bool) -> Option<Startup> {
        (!configured && !onboarding_complete(self.data_dir())).then(Startup::default)
    }

    pub async fn startup_guide(
        &self,
        tutorial: &'static Tutorial,
        version: &'static str,
        configured: bool,
        platform: DesktopPlatform,
    ) -> Option<Startup> {
        let root = self.data_dir().to_owned();
        let mut startup = match tokio::task::spawn_blocking(move || {
            Startup::from_document(read_state(&root).unwrap_or_default(), tutorial, version)
        })
        .await
        {
            Ok(startup) => startup,
            Err(error) => {
                log::warn!("Initial guide check failed: {error}");
                return self.startup_guide_fallback(configured);
            }
        };
        let api = &self.services().platform;
        if platform == DesktopPlatform::Windows {
            startup.hotkey_failed = api
                .hotkey_status()
                .await
                .is_ok_and(|s| s.state == HotkeyStatusState::Failed);
        }
        let check = || tokio::time::timeout(Duration::from_secs(4), api.permission_snapshot());
        let mut snapshot = check().await.ok().and_then(Result::ok);
        // Verify a transient denial once before routing an existing user to recovery.
        if !startup.is_new(configured)
            && !startup.dismissed
            && snapshot
                .as_ref()
                .is_some_and(|s| needs_startup_recheck(s, platform == DesktopPlatform::MacOs))
        {
            tokio::time::sleep(Duration::from_millis(250)).await;
            if let Ok(Ok(fresh)) = check().await {
                snapshot = Some(fresh);
            }
        }
        startup.permissions = snapshot;
        Some(startup)
    }
}

pub struct GuideSave {
    progress: Progress,
    leave: Option<bool>,
}

impl GuideSave {
    pub fn publish(
        self,
        backend: &OpenLessBackend,
        tutorial: &Tutorial,
        version: &str,
    ) -> std::io::Result<()> {
        let mark = self.leave == Some(true)
            || self.progress.step.is_tutorial()
            || self.progress.step == GuideStep::Finish;
        let progress = serde_json::to_value(self.progress)?;
        update_onboarding(backend.data_dir(), |data| {
            if let Some(finished) = self.leave {
                data["finished"] = finished.into();
                data["dismissed"] = (!finished).into();
                if mark {
                    data["tutorials"][&tutorial.id] = json!({
                        "revision": tutorial.revision, "appVersion": version,
                        "skipped": !finished, "completedAt": crate::timestamps::now_utc_text()
                    });
                }
            }
            data["guideProgress"] = progress;
        })
    }
}

pub fn permitted(value: Permission) -> bool {
    matches!(value, Permission::Granted | Permission::Unsupported)
}

fn microphone_needed(value: Permission, finished: bool) -> bool {
    !permitted(value)
        && value != Permission::NoDevice
        && !(finished && value == Permission::Unknown)
}

fn needs_startup_recheck(snapshot: &PermissionSnapshot, check_accessibility: bool) -> bool {
    matches!(
        snapshot.microphone,
        Permission::Denied | Permission::Restricted
    ) || (check_accessibility
        && matches!(
            snapshot.accessibility,
            Permission::Denied | Permission::Restricted
        ))
}

pub fn can_start_deferred_platform(
    defer_platform_start: bool,
    startup_guide_ready: bool,
    guide_waits_for_access: bool,
) -> bool {
    defer_platform_start && startup_guide_ready && !guide_waits_for_access
}
