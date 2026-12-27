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
    pub(crate) async fn check(&mut self, core: &openless_core::OpenLessBackend) {
        let api = &core.services().platform;
        if cfg!(windows) {
            self.hotkey_failed = api
                .hotkey_status()
                .await
                .is_ok_and(|v| v.state == openless_core::shared_types::HotkeyStatusState::Failed);
        }
        self.permissions = tokio::time::timeout(
            std::time::Duration::from_secs(4),
            api.permission_snapshot(),
        )
        .await
        .ok()
        .and_then(Result::ok);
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
        waits_for_access(
            self.guide_open(),
            &self.guide.progress.step,
            self.settings.privacy.accessibility,
        )
    }

    pub fn guide_open(&self) -> bool {
        self.page == Page::Guide || self.setup_open()
    }
    pub(crate) fn setup_closed(&mut self) {
        self.guide.setup = None;
    }
    pub(crate) fn guide_start(&mut self, startup: Startup, cx: &mut Context<Self>) {
        if let Some(snapshot) = &startup.permissions {
            self.settings.privacy.microphone = Some(snapshot.microphone);
            self.settings.privacy.accessibility = Some(snapshot.accessibility);
        }
        if self.page != Page::Overview || self.has_dialog() || startup.dismissed {
            return;
        }
        let configured = self.services.setup_complete();
        let new = !startup.finished
            && startup
                .progress
                .as_ref()
                .map_or(!configured, |p| !p.finished);
        let mut progress = startup.progress.unwrap_or_default();
        let mut tutorial = false;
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
            } else if startup.permissions.as_ref().is_some_and(|p| {
                !permitted(p.microphone)
                    && p.microphone != Permission::NoDevice
                    && !(startup.finished && p.microphone == Permission::Unknown)
            }) {
                progress.step = "microphone".into();
            } else if startup.tutorial {
                progress.step = "tutorialShortcut".into();
                tutorial = true
            } else {
                return;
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
        self.show_guide(false, cx);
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

fn waits_for_access(open: bool, step: &str, access: Option<Permission>) -> bool {
    open && (matches!(step, "welcome" | "microphone" | "accessibility")
        || access != Some(Permission::Granted))
}

#[cfg(test)]
mod shortcut_lifecycle_tests {
    use super::{Permission, waits_for_access};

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
}
