mod setup;
mod stage;
mod video;

use crate::{
    shell::{Page, Workspace},
    widgets::*,
};
use gpui::{prelude::*, *};
use gpui_component::input::InputState;
use openless_application::desktop_files::{onboarding as read_state, update_onboarding};
use openless_core::{PermissionState as Permission, shared_types::PipelineMode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::LazyLock,
};

const STEPS: &[&str] = &[
    "welcome",
    "microphone",
    "accessibility",
    "mode",
    "recognition",
    "polish",
    "shortcut",
    "tutorialShortcut",
    "tutorialAdvanced",
    "tutorialMaterials",
    "finish",
];
static MANIFEST: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/guide/desktop-guide.json"))
        .expect("guide manifest")
});

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct Progress {
    version: u8,
    step: String,
    name: String,
    answers: BTreeMap<String, String>,
    finished: bool,
}
impl Default for Progress {
    fn default() -> Self {
        Self {
            version: 1,
            step: "welcome".into(),
            name: String::new(),
            answers: Default::default(),
            finished: false,
        }
    }
}
impl Progress {
    fn sanitize(mut self) -> Option<Self> {
        if self.step == "features" {
            self.step = "tutorialShortcut".into()
        }
        if self.version != 1 || !STEPS.contains(&self.step.as_str()) {
            return None;
        }
        self.name = self.name.chars().take(40).collect();
        self.answers
            .retain(|k, v| STEPS.contains(&k.as_str()) && matches!(v.as_str(), "done" | "later"));
        Some(self)
    }
}
pub(crate) struct Startup {
    finished: bool,
    dismissed: bool,
    progress: Option<Progress>,
    tutorial: bool,
    permissions: Option<openless_core::PermissionSnapshot>,
    hotkey_failed: bool,
}

pub fn onboarding_complete(root: &Path) -> bool {
    read_state(root).is_ok_and(|data| data["finished"] == true || data["dismissed"] == true)
}

impl Startup {
    pub(crate) fn fallback_new() -> Self {
        Self {
            finished: false,
            dismissed: false,
            progress: None,
            tutorial: false,
            permissions: None,
            hotkey_failed: false,
        }
    }

    pub(crate) fn load(root: &Path) -> Self {
        let data = read_state(root).unwrap_or_default();
        let finished = data["finished"] == true;
        let progress = serde_json::from_value::<Progress>(data["guideProgress"].clone())
            .ok()
            .and_then(Progress::sanitize);
        let manifest = &*MANIFEST;
        let id = manifest["id"].as_str().unwrap_or_default();
        let tutorial = manifest["maxAppVersion"].as_str().is_none_or(|value| {
            let max = semver::Version::parse(value);
            let now = semver::Version::parse(env!("CARGO_PKG_VERSION"));
            matches!((now,max),(Ok(now),Ok(max)) if now<=max)
        }) && data["tutorials"][id]["revision"].as_u64().unwrap_or(0)
            < manifest["revision"].as_u64().unwrap_or(0);
        Self {
            finished,
            dismissed: data["dismissed"] == true,
            progress,
            tutorial,
            permissions: None,
            hotkey_failed: false,
        }
    }
    fn is_new(&self, configured: bool) -> bool {
        !self.finished
            && self
                .progress
                .as_ref()
                .map_or(!configured, |p| !p.finished)
    }

    fn needs_permission_gate(&self, configured: bool, check_accessibility: bool) -> bool {
        if self.dismissed {
            return false;
        }
        if self.is_new(configured) {
            return true;
        }
        self.permissions.as_ref().is_some_and(|p| {
            (check_accessibility && !permitted(p.accessibility))
                || (!permitted(p.microphone)
                    && p.microphone != Permission::NoDevice
                    && !(self.finished && p.microphone == Permission::Unknown))
        })
    }

    fn needs_guide(&self, configured: bool, check_accessibility: bool) -> bool {
        !self.dismissed
            && (self.needs_permission_gate(configured, check_accessibility)
                || self.hotkey_failed
                || self.tutorial)
    }

    /// Merges fresher live permission updates into a deferred startup snapshot so
    /// a stale startup check cannot overwrite later grants or keep an already-onboarded
    /// user blocked on deferred platform startup. Returns `true` when deferred platform
    /// startup is now unblocked (never `true` while first-time onboarding is still required).
    fn reconcile_live_permissions(
        &mut self,
        configured: bool,
        check_accessibility: bool,
        microphone: Option<Permission>,
        accessibility: Option<Permission>,
    ) -> bool {
        if let Some(snapshot) = self.permissions.as_mut() {
            if let Some(mic) = microphone {
                snapshot.microphone = mic;
            }
            if let Some(acc) = accessibility {
                snapshot.accessibility = acc;
            }
        } else if let (Some(microphone), Some(accessibility)) = (microphone, accessibility) {
            self.permissions = Some(openless_core::PermissionSnapshot {
                microphone,
                accessibility,
            });
        }
        !self.is_new(configured) && !self.needs_permission_gate(configured, check_accessibility)
    }

    pub(crate) async fn check(
        &mut self,
        core: &openless_core::OpenLessBackend,
        configured: bool,
    ) {
        let api = &core.services().platform;
        if cfg!(windows) {
            self.hotkey_failed = api
                .hotkey_status()
                .await
                .is_ok_and(|v| v.state == openless_core::shared_types::HotkeyStatusState::Failed);
        }
        let mut snapshot = tokio::time::timeout(
            std::time::Duration::from_secs(4),
            api.permission_snapshot(),
        )
        .await
        .ok()
        .and_then(Result::ok);
        // Re-verify once for already-onboarded users before routing them into
        // permission recovery so a transient startup TCC glitch does not trap them.
        if !self.is_new(configured)
            && !self.dismissed
            && snapshot.as_ref().is_some_and(|s| {
                needs_startup_recheck(s, cfg!(target_os = "macos"))
            })
        {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            if let Ok(Ok(fresh)) = tokio::time::timeout(
                std::time::Duration::from_secs(4),
                api.permission_snapshot(),
            )
            .await
            {
                snapshot = Some(fresh);
            }
        }
        self.permissions = snapshot;
    }
}

struct Save {
    progress: Progress,
    leave: Option<bool>,
    mark: bool,
}
impl Save {
    fn publish(self, root: PathBuf) -> anyhow::Result<()> {
        let progress = serde_json::to_value(self.progress)?;
        update_onboarding(&root, |data| {
            if let Some(finished) = self.leave {
                data["finished"] = finished.into();
                data["dismissed"] = (!finished).into();
                if self.mark {
                    let id = MANIFEST["id"].as_str().unwrap_or("desktop-guide");
                    data["tutorials"][id] = json!({"revision":MANIFEST["revision"],"appVersion":env!("CARGO_PKG_VERSION"),"skipped":!finished,"completedAt":openless_core::timestamps::now_utc_text()});
                }
            }
            data["guideProgress"] = progress;
        })?;
        Ok(())
    }
}
#[derive(Default)]
pub(crate) struct Guide {
    progress: Progress,
    previous: Page,
    setup: Option<setup::Setup>,
    return_to_privacy: bool,
    reopened: bool,
    tutorial_only: bool,
    permission_recovery: bool,
    recovery_finished: bool,
    deferred_startup: Option<Startup>,
    pending: Option<Save>,
    pub writing: bool,
    name: Option<Entity<InputState>>,
    error: Option<SharedString>,
    video: Option<Entity<video::Video>>,
    video_origin: Option<Point<Pixels>>,
    surface: crate::motion::Surface,
    setup_overlay: crate::motion::Overlay,
    direction: i8,
    checking: bool,
}
impl Workspace {
    pub(crate) fn stop_guide_video(&mut self) {
        self.guide.video = None;
    }
    pub(crate) fn guide_waits_for_access(&self) -> bool {
        waits_for_access_with_mode(
            self.guide_open(),
            &self.guide.progress.step,
            self.settings.privacy.accessibility,
            self.guide.permission_recovery,
            cfg!(target_os = "macos"),
        )
    }

    pub(crate) fn reconcile_guide_permission_recovery(&mut self, cx: &mut Context<Self>) {
        if let Some(mut startup) = self.guide.deferred_startup.take() {
            let configured = self.services.setup_complete();
            let unblocked = startup.reconcile_live_permissions(
                configured,
                cfg!(target_os = "macos"),
                self.settings.privacy.microphone,
                self.settings.privacy.accessibility,
            );
            let keep_deferred = startup.needs_guide(configured, cfg!(target_os = "macos"));
            if keep_deferred {
                self.guide.deferred_startup = Some(startup);
            }
            if unblocked && !self.startup_guide_ready {
                self.startup_guide_ready = true;
                self.start_after_setup(cx);
                cx.notify();
            }
        }
        if !self.guide_open() || !self.guide.permission_recovery {
            return;
        }
        match recovery_action(
            &self.guide.progress.step,
            cfg!(target_os = "macos"),
            self.guide.recovery_finished,
            self.settings.privacy.accessibility,
            self.settings.privacy.microphone,
        ) {
            RecoveryAction::Stay => {}
            RecoveryAction::MoveToStep(step) => {
                self.guide.progress.step = step.into();
                self.start_after_setup(cx);
                cx.notify();
            }
            RecoveryAction::Exit => {
                if !can_exit_permission_recovery(self.has_dialog()) {
                    // Keep `permission_recovery` armed so recovery retries once the dialog closes,
                    // while still allowing deferred platform hotkeys to start if access is granted.
                    self.start_after_setup(cx);
                    return;
                }
                if self.guide.return_to_privacy {
                    self.setup_closed();
                    self.open_settings("privacy", "", cx);
                    self.settings.previous = self.guide.previous;
                    self.settings.focus_search = false;
                } else {
                    self.go(self.guide.previous, cx);
                }
                if !self.guide_open() {
                    self.guide.permission_recovery = false;
                    self.guide.recovery_finished = false;
                    self.guide.video = None;
                    self.guide.name = None;
                    self.guide.checking = false;
                    self.start_after_setup(cx);
                    self.ui.refocus = true;
                    cx.notify();
                } else {
                    self.start_after_setup(cx);
                }
            }
        }
    }

    pub fn guide_open(&self) -> bool {
        self.page == Page::Guide || self.setup_open()
    }
    pub(crate) fn setup_closed(&mut self) {
        self.guide.setup = None;
    }
    pub(crate) fn flush_deferred_startup_guide(&mut self, cx: &mut Context<Self>) {
        let Some(mut startup) = self.guide.deferred_startup.take() else {
            return;
        };
        let configured = self.services.setup_complete();
        let _ = startup.reconcile_live_permissions(
            configured,
            cfg!(target_os = "macos"),
            self.settings.privacy.microphone,
            self.settings.privacy.accessibility,
        );
        let ready = self.guide_start(startup, cx);
        if ready {
            self.startup_guide_ready = true;
            self.start_after_setup(cx);
            cx.notify();
        }
    }

    pub(crate) fn after_dialog_closed(&mut self, cx: &mut Context<Self>) {
        if self.has_dialog() {
            return;
        }
        self.flush_deferred_startup_guide(cx);
        self.reconcile_guide_permission_recovery(cx);
    }

    /// Returns `true` when initial startup guide handling has settled and deferred
    /// platform startup may proceed (subject to `guide_waits_for_access()`).
    pub(crate) fn guide_start(&mut self, startup: Startup, cx: &mut Context<Self>) -> bool {
        if let Some(snapshot) = &startup.permissions {
            self.settings.privacy.microphone = Some(snapshot.microphone);
            self.settings.privacy.accessibility = Some(snapshot.accessibility);
        }
        let configured = self.services.setup_complete();
        let needs_gate = startup.needs_permission_gate(configured, cfg!(target_os = "macos"));
        let needs_guide = startup.needs_guide(configured, cfg!(target_os = "macos"));
        if !needs_guide {
            return true;
        }
        if self.guide_open() {
            return true;
        }
        if self.page != Page::Overview || self.has_dialog() {
            self.guide.deferred_startup = Some(startup);
            // Only keep deferred platform startup blocked when onboarding or permission
            // recovery still needs to be shown; a tutorial-only prompt can wait safely.
            return !needs_gate;
        }
        let new = startup.is_new(configured);
        let mut progress = startup.progress.unwrap_or_default();
        let mut tutorial = false;
        let mut permission_recovery = false;
        if !new {
            if startup.hotkey_failed {
                progress.step = "shortcut".into()
            } else if cfg!(target_os = "macos")
                && startup
                    .permissions
                    .as_ref()
                    .is_some_and(|p| !permitted(p.accessibility))
            {
                progress.step = "accessibility".into();
                permission_recovery = true;
            } else if startup.permissions.as_ref().is_some_and(|p| {
                !permitted(p.microphone)
                    && p.microphone != Permission::NoDevice
                    && !(startup.finished && p.microphone == Permission::Unknown)
            }) {
                progress.step = "microphone".into();
                permission_recovery = true;
            } else if startup.tutorial {
                progress.step = "tutorialShortcut".into();
                tutorial = true
            } else {
                return true;
            }
        }
        if self.prefs.start_minimized
            && !new
            && matches!(progress.step.as_str(), "accessibility" | "microphone")
        {
            let _ = self.desktop.messages.try_send(crate::HostMessage::Action(
                openless_core::HostAction::ShowMain,
            ));
        }
        progress.finished = false;
        self.guide.progress = progress;
        self.guide.tutorial_only = tutorial;
        self.guide.permission_recovery = permission_recovery;
        self.guide.recovery_finished = startup.finished;
        self.show_guide(false, cx);
        self.guide_open()
    }
    pub fn show_guide(&mut self, reopen: bool, cx: &mut Context<Self>) {
        if self.guide_open() {
            return;
        }
        self.guide.reopened = reopen;
        self.resolve_notification("hotkey-failed", cx);
        self.resolve_notification("platform-start-failed", cx);
        self.guide.return_to_privacy =
            self.page == Page::Settings && self.settings.section == "privacy";
        self.guide.previous = if self.page == Page::Settings {
            self.settings.previous
        } else {
            self.page
        };
        if reopen {
            self.guide.tutorial_only = false;
            self.guide.permission_recovery = false;
            self.guide.recovery_finished = false;
            self.guide.progress = Progress::default();
        }
        self.guide.error = None;
        self.guide.direction = 1;
        if !self
            .guide_steps()
            .contains(&self.guide.progress.step.as_str())
        {
            self.guide.progress.step = "recognition".into()
        }
        self.go(Page::Guide, cx);
        self.check_permissions(cx);
    }
    fn guide_steps(&self) -> Vec<&'static str> {
        let multi = self.multimodal();
        STEPS
            .iter()
            .copied()
            .filter(|id| {
                (!self.guide.tutorial_only || id.starts_with("tutorial") || *id == "finish")
                    && (cfg!(target_os = "macos") || *id != "accessibility")
                    && (!multi || *id != "polish")
            })
            .collect()
    }
    fn multimodal(&self) -> bool {
        self.prefs.multimodal_pipeline_enabled
            && self.prefs.pipeline_mode == PipelineMode::Multimodal
    }
    fn guide_name(&mut self, cx: &App) {
        if let Some(input) = &self.guide.name {
            self.guide.progress.name = input.read(cx).value().trim().chars().take(40).collect();
        }
    }
    fn write_guide(&mut self, leave: Option<bool>, cx: &mut Context<Self>) {
        let progress = self.guide.progress.clone();
        let mark = leave == Some(true)
            || progress.step.starts_with("tutorial")
            || progress.step == "finish";
        self.guide.pending = Some(Save {
            progress,
            leave,
            mark,
        });
        self.drain_guide(cx);
    }
    fn drain_guide(&mut self, cx: &mut Context<Self>) {
        if self.guide.writing {
            return;
        }
        let Some(save) = self.guide.pending.take() else {
            return;
        };
        let root = self.desktop.core.config().data_dir.clone();
        self.guide.writing = true;
        self.work(
            cx,
            async move { tokio::task::spawn_blocking(move || save.publish(root)).await? },
            |s, result, cx| {
                s.guide.writing = false;
                if result.is_err() {
                    s.guide.error = Some(s.t("desktopGuide.storageError"));
                }
                s.drain_guide(cx);
                s.finish_save(cx);
            },
        );
    }
    fn guide_move(&mut self, direction: isize, answer: Option<&str>, cx: &mut Context<Self>) {
        self.guide_name(cx);
        let steps = self.guide_steps();
        let step = &self.guide.progress.step;
        let index = steps.iter().position(|id| id == step).unwrap_or(0);
        if let Some(value) = answer {
            self.guide
                .progress
                .answers
                .insert(step.clone(), value.into());
        }
        let next = index.saturating_add_signed(direction).min(steps.len() - 1);
        self.guide.progress.step = steps[next].into();
        self.guide.permission_recovery = false;
        self.guide.recovery_finished = false;
        self.start_after_setup(cx);
        self.guide.video = None;
        self.guide.video_origin = None;
        self.guide.error = None;
        self.guide.direction = if direction >= 0 { 1 } else { -1 };
        self.ui.refocus = true;
        self.write_guide(None, cx);
        cx.notify();
    }
    fn leave_guide(&mut self, finished: bool, cx: &mut Context<Self>) {
        self.guide_name(cx);
        self.guide.progress.finished = finished;
        self.suppress_cloud_prompt();
        self.guide.video = None;
        self.guide.name = None;
        self.guide.checking = false;
        self.guide.permission_recovery = false;
        self.guide.recovery_finished = false;
        if !self.guide.reopened || finished {
            self.write_guide(Some(finished || self.guide.tutorial_only), cx);
        }
        if self.guide.return_to_privacy {
            self.open_settings("privacy", "", cx);
            self.settings.previous = self.guide.previous;
            self.settings.focus_search = false;
        } else {
            self.go(self.guide.previous, cx);
        }
        self.start_after_setup(cx);
        self.ui.refocus = true;
        cx.notify()
    }
    fn guide_primary_disabled(&self, step: &str) -> bool {
        self.guide.checking
            || self.settings.privacy.requesting()
            || match step {
                "microphone" => matches!(
                    self.settings.privacy.microphone,
                    None | Some(Permission::NoDevice)
                ),
                "accessibility" => self.settings.privacy.accessibility.is_none(),
                "mode" => self.prefs.pipeline_mode == PipelineMode::Deepseek,
                "shortcut" => self.prefs.dictation_hotkey.is_unassigned(),
                _ => false,
            }
    }
    fn continue_guide(&mut self, cx: &mut Context<Self>) {
        if self.guide_primary_disabled(&self.guide.progress.step) || self.has_dialog() {
            return;
        }
        let step = self.guide.progress.step.as_str();
        match step {
            "finish" => return self.leave_guide(true, cx),
            "microphone" | "accessibility" => {
                let mic = step == "microphone";
                let perm = if mic {
                    self.settings.privacy.microphone
                } else {
                    self.settings.privacy.accessibility
                };
                if !perm.is_some_and(permitted) {
                    if cfg!(windows) && mic {
                        self.open_permission("microphone", cx)
                    } else {
                        self.request_permission(mic, cx)
                    }
                    return;
                }
            }
            "recognition" | "polish" => {
                let core = self.desktop.core.clone();
                let current = step.to_owned();
                self.guide.checking = true;
                self.work(
                    cx,
                    async move { Ok(core.get_credentials_status().await?) },
                    move |s, result, cx| {
                        s.guide.checking = false;
                        if !s.guide_open() || s.guide.progress.step != current {
                            return;
                        }
                        match result {
                            Ok(status)
                                if match current.as_str() {
                                    "polish" => status.polish_ready(),
                                    _ => status.recognition_ready(),
                                } =>
                            {
                                s.services = status;
                                s.guide_move(1, Some("done"), cx);
                            }
                            _ => s.guide.error = Some(s.t("desktopGuide.configRequired")),
                        }
                    },
                );
                cx.notify();
                return;
            }
            _ => {}
        }
        self.guide_move(1, Some("done"), cx);
    }
    pub(crate) fn guide_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.guide_open() {
            return false;
        }
        if let Some(video) = &self.guide.video
            && video.read(cx).expanded
            && key == "escape"
        {
            video.update(cx, |v, cx| {
                v.expanded = false;
                cx.notify()
            });
            cx.notify();
            return true;
        }
        match key {
            "escape" => self.leave_guide(false, cx),
            "enter"
                if self.guide.progress.step == "shortcut"
                    && self.prefs.dictation_hotkey.is_unassigned() =>
            {
                self.record_shortcut(w, cx)
            }
            "enter" => self.continue_guide(cx),
            "left" if self.guide.progress.step != "welcome" => self.guide_move(-1, None, cx),
            "right"
                if self.guide.progress.step != "welcome"
                    && self.guide.progress.step != "finish" =>
            {
                self.guide_move(1, Some("later"), cx)
            }
            _ => return false,
        }
        true
    }
}
fn permitted(value: Permission) -> bool {
    matches!(value, Permission::Granted | Permission::Unsupported)
}

fn needs_startup_recheck(
    snapshot: &openless_core::PermissionSnapshot,
    check_accessibility: bool,
) -> bool {
    matches!(
        snapshot.microphone,
        Permission::Denied | Permission::Restricted
    ) || (check_accessibility
        && matches!(
            snapshot.accessibility,
            Permission::Denied | Permission::Restricted
        ))
}

fn can_exit_permission_recovery(has_dialog: bool) -> bool {
    !has_dialog
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RecoveryAction {
    Stay,
    MoveToStep(&'static str),
    Exit,
}

fn recovery_action(
    step: &str,
    require_access: bool,
    finished: bool,
    access: Option<Permission>,
    mic: Option<Permission>,
) -> RecoveryAction {
    let access_needed = require_access && access.is_some_and(|p| !permitted(p));
    let access_unknown = require_access && access.is_none();
    let mic_needed = mic.is_some_and(|p| {
        !permitted(p) && p != Permission::NoDevice && !(finished && p == Permission::Unknown)
    });
    match step {
        "accessibility" => {
            if access_needed || access_unknown {
                RecoveryAction::Stay
            } else if mic_needed {
                RecoveryAction::MoveToStep("microphone")
            } else {
                RecoveryAction::Exit
            }
        }
        "microphone" => {
            if mic_needed || mic.is_none() {
                if !mic_needed && access_needed {
                    RecoveryAction::MoveToStep("accessibility")
                } else {
                    RecoveryAction::Stay
                }
            } else if access_needed {
                RecoveryAction::MoveToStep("accessibility")
            } else {
                RecoveryAction::Exit
            }
        }
        _ => RecoveryAction::Stay,
    }
}

fn waits_for_access_with_mode(
    open: bool,
    step: &str,
    access: Option<Permission>,
    permission_recovery: bool,
    require_access: bool,
) -> bool {
    if !open {
        return false;
    }
    if permission_recovery {
        return require_access && access != Some(Permission::Granted);
    }
    matches!(step, "welcome" | "microphone" | "accessibility")
        || access != Some(Permission::Granted)
}

#[cfg(test)]
fn waits_for_access(open: bool, step: &str, access: Option<Permission>) -> bool {
    waits_for_access_with_mode(open, step, access, false, true)
}

#[cfg(test)]
mod shortcut_lifecycle_tests {
    use super::{
        Permission, RecoveryAction, needs_startup_recheck, recovery_action, waits_for_access,
        waits_for_access_with_mode,
    };

    #[test]
    fn grant_does_not_skip_the_permission_steps() {
        for step in ["welcome", "microphone", "accessibility"] {
            assert!(waits_for_access(true, step, Some(Permission::Granted)));
        }
        assert!(waits_for_access(true, "shortcut", None));
        assert!(waits_for_access(true, "shortcut", Some(Permission::Denied)));
        assert!(!waits_for_access(
            true,
            "shortcut",
            Some(Permission::Granted)
        ));
        assert!(!waits_for_access(
            false,
            "welcome",
            Some(Permission::Denied)
        ));
    }

    #[test]
    fn startup_guide_gate_defers_first_run_and_dialog_blocked_recovery() {
        use super::{Startup, can_exit_permission_recovery};

        let fresh = Startup::fallback_new();
        assert!(fresh.needs_permission_gate(false, true));
        assert!(fresh.needs_guide(false, true));

        let mut dismissed = Startup::fallback_new();
        dismissed.dismissed = true;
        assert!(!dismissed.needs_permission_gate(false, true));
        assert!(!dismissed.needs_guide(false, true));

        let mut onboarded_tutorial = Startup::fallback_new();
        onboarded_tutorial.finished = true;
        onboarded_tutorial.tutorial = true;
        onboarded_tutorial.permissions = Some(openless_core::PermissionSnapshot {
            microphone: Permission::Granted,
            accessibility: Permission::Granted,
        });
        assert!(!onboarded_tutorial.needs_permission_gate(true, true));
        assert!(onboarded_tutorial.needs_guide(true, true));

        let mut onboarded_denied = onboarded_tutorial;
        onboarded_denied.permissions = Some(openless_core::PermissionSnapshot {
            microphone: Permission::Denied,
            accessibility: Permission::Granted,
        });
        assert!(onboarded_denied.needs_permission_gate(true, true));

        // Onboarded user deferred on Settings: live permission grant updates the
        // snapshot (preventing stale overwrites) and unblocks deferred platform start.
        let mut deferred_recovery = onboarded_denied;
        deferred_recovery.tutorial = false;
        assert!(deferred_recovery.reconcile_live_permissions(
            true,
            true,
            Some(Permission::Granted),
            Some(Permission::Granted),
        ));
        assert_eq!(
            deferred_recovery.permissions.as_ref().map(|p| p.microphone),
            Some(Permission::Granted)
        );
        assert!(!deferred_recovery.needs_permission_gate(true, true));
        assert!(!deferred_recovery.needs_guide(true, true));

        // First-time user deferred off Overview: live permission grant refreshes
        // permissions without bypassing the initial onboarding gate.
        let mut deferred_fresh = Startup::fallback_new();
        assert!(!deferred_fresh.reconcile_live_permissions(
            false,
            true,
            Some(Permission::Granted),
            Some(Permission::Granted),
        ));
        assert!(deferred_fresh.needs_permission_gate(false, true));

        assert!(!can_exit_permission_recovery(true));
        assert!(can_exit_permission_recovery(false));
    }

    #[test]
    fn transient_permission_recovery_releases_onboarded_users_and_unblocks_platform_start() {
        // Recovery on microphone/accessibility stops blocking deferred platform start
        // once accessibility is Granted (or not required on non-macOS).
        assert!(!waits_for_access_with_mode(
            true,
            "microphone",
            Some(Permission::Granted),
            true,
            true
        ));
        assert!(!waits_for_access_with_mode(
            true,
            "accessibility",
            Some(Permission::Granted),
            true,
            true
        ));
        assert!(waits_for_access_with_mode(
            true,
            "accessibility",
            Some(Permission::Denied),
            true,
            true
        ));
        assert!(!waits_for_access_with_mode(
            true,
            "microphone",
            Some(Permission::Unsupported),
            true,
            false
        ));

        // Startup re-check triggers only on Denied/Restricted.
        let denied_mic = openless_core::PermissionSnapshot {
            microphone: Permission::Denied,
            accessibility: Permission::Granted,
        };
        assert!(needs_startup_recheck(&denied_mic, true));
        let denied_acc = openless_core::PermissionSnapshot {
            microphone: Permission::Granted,
            accessibility: Permission::Restricted,
        };
        assert!(needs_startup_recheck(&denied_acc, true));
        assert!(!needs_startup_recheck(&denied_acc, false));
        let unknown = openless_core::PermissionSnapshot {
            microphone: Permission::Unknown,
            accessibility: Permission::Granted,
        };
        assert!(!needs_startup_recheck(&unknown, true));

        // Recovery exits cleanly once required permissions resolve as Granted/NoDevice.
        assert_eq!(
            recovery_action(
                "accessibility",
                true,
                true,
                Some(Permission::Granted),
                Some(Permission::Granted),
            ),
            RecoveryAction::Exit
        );
        assert_eq!(
            recovery_action(
                "accessibility",
                true,
                true,
                Some(Permission::Granted),
                Some(Permission::Denied),
            ),
            RecoveryAction::MoveToStep("microphone")
        );
        assert_eq!(
            recovery_action(
                "microphone",
                true,
                true,
                Some(Permission::Granted),
                Some(Permission::Unknown),
            ),
            RecoveryAction::Exit
        );
        assert_eq!(
            recovery_action(
                "microphone",
                true,
                false,
                Some(Permission::Granted),
                Some(Permission::Unknown),
            ),
            RecoveryAction::Stay
        );
        assert_eq!(
            recovery_action(
                "microphone",
                false,
                true,
                Some(Permission::Denied),
                Some(Permission::NoDevice),
            ),
            RecoveryAction::Exit
        );
    }
}
