mod setup;
mod stage;
mod video;
mod view_model;

use crate::{
    DESKTOP,
    shell::{Page, Workspace},
    widgets::*,
};
use gpui::{prelude::*, *};
use gpui_component::input::InputState;
use openless_core::{
    PermissionState as Permission,
    onboarding::{
        self, GuideAction, GuideMove, GuideSave, GuideSession, GuideStep, RecoveryAction,
        SetupService, Startup, StartupAction, Tutorial,
    },
    permissions::PermissionAction,
};
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Deserialize)]
struct Manifest {
    #[serde(flatten)]
    tutorial: Tutorial,
    pages: Vec<serde_json::Value>,
}

static MANIFEST: LazyLock<Manifest> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/guide/desktop-guide.json"))
        .expect("guide manifest")
});

pub(crate) fn tutorial() -> &'static Tutorial {
    &MANIFEST.tutorial
}

#[derive(Default)]
pub(crate) struct Guide {
    session: GuideSession,
    previous: Page,
    setup: Option<setup::Setup>,
    return_to_privacy: bool,
    deferred_startup: Option<Startup>,
    pending: Option<GuideSave>,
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
        self.guide_open()
            && self
                .guide
                .session
                .waits_for_access(DESKTOP, self.settings.privacy.accessibility)
    }

    pub(crate) fn reconcile_guide_permission_recovery(&mut self, cx: &mut Context<Self>) {
        if let Some(mut startup) = self.guide.deferred_startup.take() {
            let configured = self.services.setup_complete();
            let unblocked = startup.reconcile_live_permissions(
                configured,
                DESKTOP,
                self.settings.privacy.microphone,
                self.settings.privacy.accessibility,
            );
            let keep_deferred = startup.needs_guide(configured, DESKTOP);
            if keep_deferred {
                self.guide.deferred_startup = Some(startup);
            }
            if unblocked && !self.startup_guide_ready {
                self.startup_guide_ready = true;
                self.start_after_setup(cx);
                cx.notify();
            }
        }
        if !self.guide_open() {
            return;
        }
        let blocked = self.has_dialog();
        match self.guide.session.recover(
            DESKTOP,
            self.settings.privacy.accessibility,
            self.settings.privacy.microphone,
            blocked,
        ) {
            RecoveryAction::Stay => {}
            RecoveryAction::Moved => {
                self.start_after_setup(cx);
                cx.notify();
            }
            RecoveryAction::Defer => self.start_after_setup(cx),
            RecoveryAction::Exit => {
                if self.guide.return_to_privacy {
                    self.setup_closed();
                    self.open_settings("privacy", "", cx);
                    self.settings.previous = self.guide.previous;
                    self.settings.focus_search = false;
                } else {
                    self.go(self.guide.previous, cx);
                }
                if !self.guide_open() {
                    self.guide.session.stop_recovery();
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
            DESKTOP,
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
        if self.guide_open() {
            return true;
        }
        let available = self.page == Page::Overview && !self.has_dialog();
        let session = match startup.route(self.services.setup_complete(), DESKTOP, available) {
            StartupAction::Proceed => return true,
            StartupAction::Defer {
                startup,
                platform_ready,
            } => {
                self.guide.deferred_startup = Some(startup);
                return platform_ready;
            }
            StartupAction::Open(session) => session,
        };
        if self.prefs.start_minimized && session.recovering() {
            let _ = self
                .desktop
                .core
                .request_host_action(openless_core::HostAction::ShowMain);
        }
        self.guide.session = session;
        self.show_guide(false, cx);
        self.guide_open()
    }
    pub fn show_guide(&mut self, reopen: bool, cx: &mut Context<Self>) {
        if self.guide_open() {
            return;
        }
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
            self.guide.session = GuideSession::reopened();
        }
        self.guide.error = None;
        self.guide.direction = 1;
        self.guide.session.resume(DESKTOP, &self.prefs);
        self.go(Page::Guide, cx);
        self.check_permissions(cx);
    }
    fn guide_name(&mut self, cx: &App) {
        if let Some(input) = &self.guide.name {
            self.guide.session.set_name(input.read(cx).value().as_ref());
        }
    }
    fn drain_guide(&mut self, cx: &mut Context<Self>) {
        if self.guide.writing {
            return;
        }
        let Some(save) = self.guide.pending.take() else {
            return;
        };
        let core = self.desktop.core.clone();
        self.guide.writing = true;
        self.work(
            cx,
            async move {
                Ok(tokio::task::spawn_blocking(move || {
                    save.publish(&core, tutorial(), env!("CARGO_PKG_VERSION"))
                })
                .await??)
            },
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
    fn guide_move(&mut self, movement: GuideMove, cx: &mut Context<Self>) {
        self.guide_name(cx);
        let Some(save) = self.guide.session.navigate(movement, DESKTOP, &self.prefs) else {
            return;
        };
        self.start_after_setup(cx);
        self.guide.video = None;
        self.guide.video_origin = None;
        self.guide.error = None;
        self.guide.direction = match movement {
            GuideMove::Done | GuideMove::Later => 1,
            GuideMove::Jump(_) | GuideMove::Back => -1,
        };
        self.ui.refocus = true;
        self.guide.pending = Some(save);
        self.drain_guide(cx);
        cx.notify();
    }

    pub(super) fn guide_jump(&mut self, id: &'static str, cx: &mut Context<Self>) {
        if let Some(step) = GuideStep::from_id(id) {
            self.guide_move(GuideMove::Jump(step), cx);
        }
    }

    fn leave_guide(&mut self, finished: bool, cx: &mut Context<Self>) {
        self.guide_name(cx);
        self.guide.video = None;
        self.guide.name = None;
        self.guide.checking = false;
        if let Some(save) = self.guide.session.leave(finished) {
            self.guide.pending = Some(save);
            self.drain_guide(cx);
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
    fn guide_action(&self, step: GuideStep) -> Option<GuideAction> {
        if self.guide.checking || self.settings.privacy.requesting() {
            return None;
        }
        step.action(
            &self.prefs,
            self.settings.privacy.microphone,
            self.settings.privacy.accessibility,
        )
    }

    fn continue_guide(&mut self, cx: &mut Context<Self>) {
        if self.has_dialog() {
            return;
        }
        let current = self.guide.session.step();
        match self.guide_action(current) {
            None => {}
            Some(GuideAction::Continue) => self.guide_move(GuideMove::Done, cx),
            Some(GuideAction::Finish) => self.leave_guide(true, cx),
            Some(GuideAction::Authorize(target)) => {
                let observed = self.settings.privacy.permission(target);
                self.activate_permission(target, PermissionAction::Request, observed, cx)
            }
            Some(GuideAction::Check(service)) => {
                let core = self.desktop.core.clone();
                self.guide.checking = true;
                self.work(
                    cx,
                    async move { Ok(core.check_guide_service(service).await?) },
                    move |s, result, cx| {
                        s.guide.checking = false;
                        if !s.guide_open() || s.guide.session.step() != current {
                            return;
                        }
                        match result {
                            Ok(Some(status)) => {
                                s.services = status;
                                s.guide_move(GuideMove::Done, cx);
                            }
                            _ => s.guide.error = Some(s.t("desktopGuide.configRequired")),
                        }
                    },
                );
                cx.notify();
            }
        }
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
                if self.guide.session.step() == GuideStep::Shortcut
                    && self.prefs.dictation_hotkey.is_unassigned() =>
            {
                self.record_shortcut(w, cx)
            }
            "enter" => self.continue_guide(cx),
            "left" if self.guide.session.step() != GuideStep::Welcome => {
                self.guide_move(GuideMove::Back, cx)
            }
            "right"
                if self.guide.session.step() != GuideStep::Welcome
                    && self.guide.session.step() != GuideStep::Finish =>
            {
                self.guide_move(GuideMove::Later, cx)
            }
            _ => return false,
        }
        true
    }
}
