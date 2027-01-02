use crate::{Desktop, Effect, Lesson, Platform, ui::*};
use openless_facade::{
    lifecycle::*,
    providers::{Pipeline, ProviderRole},
    *,
};

mod details;
mod video;
#[derive(Default)]
pub(super) struct Guide {
    player: video::Player,
    state: Option<GuideState>,
    name: String,
}
impl Guide {
    pub(super) fn left(&self) -> bool {
        self.state
            .as_ref()
            .is_some_and(|state| state.dismissed && state.step.is_none())
    }
    pub fn active(&self) -> bool {
        self.state.as_ref().is_some_and(|s| s.step.is_some())
    }
}
fn copy(step: GuideStep) -> (&'static str, &'static str) {
    use GuideStep::*;
    match step {
        Welcome => ("desktopGuide.title", "desktopGuide.intro"),
        InputMonitoring => (
            "desktopGuide.inputMonitoringTitle",
            "desktopGuide.inputMonitoringBody",
        ),
        Microphone => (
            "desktopGuide.microphoneTitle",
            "desktopGuide.microphoneBody",
        ),
        Accessibility => (
            "desktopGuide.accessibilityTitle",
            "desktopGuide.accessibilityBody",
        ),
        Mode => ("desktopGuide.modeTitle", "desktopGuide.modeBody"),
        Recognition => (
            "desktopGuide.recognitionTitle",
            "desktopGuide.recognitionBody",
        ),
        Polish => ("desktopGuide.polishTitle", "desktopGuide.polishBody"),
        Shortcut => ("desktopGuide.shortcutTitle", "desktopGuide.shortcutBody"),
        TutorialShortcut => (
            "desktopGuide.tutorialShortcutTitle",
            "desktopGuide.tutorialShortcutBody",
        ),
        TutorialAdvanced => (
            "desktopGuide.tutorialAdvancedTitle",
            "desktopGuide.tutorialAdvancedSelection",
        ),
        TutorialMaterials => (
            "desktopGuide.tutorialMaterialsTitle",
            "desktopGuide.tutorialMaterialsBody",
        ),
        Finish => ("desktopGuide.finishTitle", "desktopGuide.finishBody"),
    }
}
fn scoped_access(u: &Ui) -> bool {
    u.env.platform == Platform::MacOS && u.env.resources.scoped_app_access()
}
pub(super) fn access_hint(u: &Ui) -> &'static str {
    if scoped_access(u) {
        "desktop.appAccessHint"
    } else {
        "desktopGuide.accessibilityHint"
    }
}
pub(super) fn permission_label(u: &Ui, permission: Permission) -> &'static str {
    match permission {
        Permission::Microphone => "settings.permissions.micLabel",
        Permission::DocumentAccess if scoped_access(u) => "desktop.appAccessLabel",
        Permission::DocumentAccess => "settings.permissions.accLabel",
        Permission::GlobalInput => "settings.permissions.hotkeyLabel",
        Permission::SystemAudio => "settings.permissions.systemAudio",
        Permission::Notifications => "desktop.notifications",
    }
}
impl Desktop {
    pub(super) fn show_guide(&mut self, state: GuideState) {
        let previous = self.guide.state.as_ref().and_then(|s| s.step);
        if previous != state.step {
            self.guide.name = state.name.clone();
            self.guide.player = video::Player::new(self.env.reduce_motion);
            if matches!(
                previous,
                Some(
                    GuideStep::TutorialAdvanced
                        | GuideStep::TutorialMaterials
                        | GuideStep::TutorialShortcut
                )
            ) {
                self.effects.push(Effect::StopTutorial);
            }
            self.modal = None;
        }
        self.guide.state = Some(state);
    }
    pub(super) fn permission_gate(&self, u: &Ui, list: &[Permission]) -> Control {
        let mut content = vec![u.title("settings.permissions.title")];
        for &permission in list {
            let label = permission_label(u, permission);
            content.push(u.button(label, Button::Primary, move |d| {
                d.lifecycle(LifecycleCommand::RequestPermission(permission))
            }));
        }
        u.col(content).align(Align::Center).justify(Justify::Center)
    }
    fn continue_guide(&mut self) {
        let Some(state) = &self.guide.state else {
            return;
        };
        match state.action {
            GuideAction::Blocked => {}
            GuideAction::Authorize(_) => self.lifecycle(LifecycleCommand::AdvanceOnboarding),
            _ if state.step == Some(GuideStep::Welcome) && self.guide.name != state.name => {
                let save = LifecycleCommand::SetGuideName(self.guide.name.clone());
                self.submit(Command::Lifecycle(save), |d, _, _| {
                    d.lifecycle(LifecycleCommand::NavigateGuide(GuideMove::Done))
                })
            }
            _ => self.lifecycle(LifecycleCommand::NavigateGuide(GuideMove::Done)),
        }
    }
    pub(super) fn guide_view(&self, u: &Ui) -> Control {
        use GuideStep::*;
        let Some(state) = &self.guide.state else {
            return u.loading();
        };
        let Some(current) = state.step else {
            return u.loading();
        };
        let mut top = vec![
            u.passive(u.t("app.name"), Kind::Image("app/logo.png".into()))
                .size(28., 28.),
            u.text(u.t("app.name"), 17., Weight::Semibold, u.p.ink)
                .grow(),
        ];
        {
            top.push(u.button("desktopGuide.skipAll", Button::Ghost, |d| {
                d.lifecycle(LifecycleCommand::DismissGuide)
            }))
        }
        let omni = state.action == GuideAction::Check(SetupService::Omni)
            || self
                .providers
                .as_ref()
                .is_some_and(|p| p.configuration.pipeline == Pipeline::Multimodal);
        let (title, body) = if current == Accessibility && scoped_access(u) {
            (
                "desktopGuide.accessibilityTitle",
                "desktopGuide.scopedAccessBody",
            )
        } else if current == Recognition && omni {
            ("desktopGuide.omniTitle", "desktopGuide.omniBody")
        } else {
            copy(current)
        };
        let dictation = self.shortcut_label(u, HotkeyAction::Dictation);
        let suffix = if state.name.trim().is_empty() {
            String::new()
        } else {
            u.fmt("desktopGuide.greetingName", &[("name", state.name.clone())])
        };
        let heading = |key: &str| match key {
            "desktopGuide.tutorialShortcutTitle" => u.fmt(key, &[("key", dictation.clone())]),
            "desktopGuide.finishTitle" => u.fmt(key, &[("name", suffix.clone())]),
            _ => u.t(key),
        };
        let welcome = current == Welcome;
        let mut detail = vec![
            u.text(
                heading(title),
                if welcome { 28. } else { 22. },
                Weight::Semibold,
                u.p.ink,
            )
            .line(if welcome { 38. } else { 32. }),
        ];
        if !matches!(
            current,
            TutorialShortcut | TutorialAdvanced | TutorialMaterials
        ) {
            detail.push(
                u.text(u.t(body), 14., Weight::Regular, u.p.secondary)
                    .line(26.),
            );
        }
        let mut side = None;
        match current {
            Welcome => {
                detail.push(
                    u.text(
                        u.t("desktopGuide.welcomeBody"),
                        14.,
                        Weight::Regular,
                        u.p.secondary,
                    )
                    .line(26.),
                );
                detail.push(
                    u.field("desktopGuide.name", &self.guide.name, |d, v| {
                        d.guide.name = v
                    })
                    .height(42.)
                    .style(|l| l.hide_label = true),
                );
                detail.push(u.row(vec![u.tap(
                    "restore-vault",
                    u.t("desktopGuide.restoreFromCloud"),
                    Kind::IconButton {
                        icon: "cloud".into(),
                        active: false,
                        icon_only: false,
                        variant: Button::Secondary,
                    },
                    Self::guide_restore,
                )]));
            }
            InputMonitoring => detail.extend(self.guide_permission(
                u,
                Permission::GlobalInput,
                "desktopGuide.inputMonitoringHint",
            )),
            Microphone | Accessibility => {
                let key = if current == Accessibility {
                    access_hint(u)
                } else if u.env.platform == Platform::Windows {
                    "desktopGuide.windowsMicrophoneHint"
                } else {
                    "desktopGuide.microphoneHint"
                };
                let permission = if current == Microphone {
                    Permission::Microphone
                } else {
                    Permission::DocumentAccess
                };
                detail.extend(self.guide_permission(u, permission, key));
            }
            Mode => {
                for (pipeline, key, description) in [
                    (
                        Pipeline::Traditional,
                        "desktopGuide.traditional",
                        "desktopGuide.traditionalHint",
                    ),
                    (
                        Pipeline::Multimodal,
                        "desktopGuide.multimodal",
                        "desktopGuide.multimodalHint",
                    ),
                ] {
                    let selected = self
                        .providers
                        .as_ref()
                        .is_some_and(|p| p.configuration.pipeline == pipeline);
                    detail.push(
                        u.tap(key, u.t(key), Kind::Row(u.t(description)), move |d| {
                            d.set_pipeline(pipeline)
                        })
                        .fill(if selected { u.p.subtle } else { u.p.card })
                        .round(12.)
                        .pad(12., 16.),
                    );
                }
            }
            Recognition | Polish => {
                let role = match state.action {
                    _ if current == Recognition && omni => ProviderRole::Omni,
                    GuideAction::Check(SetupService::Polish) => ProviderRole::LanguageModel,
                    _ if current == Polish => ProviderRole::LanguageModel,
                    _ => ProviderRole::Asr,
                };
                detail.push(self.service_summary(u, state.service_channel, role));
                detail.push(self.guide_links(u, role));
            }
            Shortcut => {
                detail.push(self.shortcut_button(u, HotkeyAction::Dictation));
                detail.push(u.hint(if u.env.platform == Platform::Windows {
                    "desktopGuide.windowsShortcutHint"
                } else {
                    "desktopGuide.shortcutHint"
                }));
            }
            TutorialShortcut | TutorialAdvanced | TutorialMaterials => {
                detail.push(self.lesson_points(u, current));
                detail.push(u.row(vec![self.guide_help(u)]));
                let width = (u.env.width - 104.).clamp(360., 920.) * 0.56;
                let clip = match current {
                    TutorialShortcut => Lesson::Shortcut,
                    TutorialAdvanced => Lesson::Advanced,
                    _ => Lesson::Materials,
                };
                side = Some(if self.guide.player.expanded {
                    u.col(vec![]).size(width, width * 0.65)
                } else {
                    self.tutorial(u, clip, width)
                });
            }
            Finish => {
                let mut summary = vec![];
                for &step in &state.steps {
                    if matches!(
                        step,
                        Welcome
                            | Mode
                            | Finish
                            | TutorialShortcut
                            | TutorialMaterials
                            | TutorialAdvanced
                    ) {
                        continue;
                    }
                    let label = if step == Recognition && omni {
                        "desktopGuide.omniTitle"
                    } else {
                        copy(step).0
                    };
                    let done = state.done.contains(&step);
                    let title = heading(label);
                    let status = u.passive(
                        u.t(if done {
                            "desktopGuide.allSet"
                        } else {
                            "desktopGuide.deferred"
                        }),
                        Kind::Tag(if done { Tone::Success } else { Tone::Neutral }),
                    );
                    summary.push(
                        u.tap(
                            ("jump", label),
                            &title,
                            Kind::ActionGroup(
                                Axis::Row,
                                vec![
                                    u.text(&title, 13., Weight::Regular, u.p.text).grow(),
                                    status,
                                    u.glyph("chevRight", 13., u.p.muted),
                                ],
                            ),
                            move |d| {
                                d.lifecycle(LifecycleCommand::NavigateGuide(GuideMove::Jump(step)))
                            },
                        )
                        .gap(10.)
                        .round(8.)
                        .pad(4., 8.)
                        .align(Align::Center)
                        .style(|l| {
                            l.min_height = Some(42.);
                            l.hover = Some(u.p.surface)
                        }),
                    );
                }
                if state.steps.iter().any(|v| {
                    matches!(
                        v,
                        Microphone
                            | Accessibility
                            | InputMonitoring
                            | Recognition
                            | Polish
                            | Shortcut
                    ) && !state.done.contains(v)
                }) {
                    detail.push(u.hint("desktopGuide.finishPending"))
                }
                detail.push(u.row(vec![self.guide_help(u)]));
                side = Some(u.card(summary).gap(2.).grow());
            }
        }
        let next = match (current, state.action) {
            (Welcome, _) => "desktopGuide.start",
            (Finish, _) => "desktopGuide.enter",
            (_, GuideAction::Authorize(_))
                if matches!(current, Accessibility | InputMonitoring)
                    || u.env.platform == Platform::Windows =>
            {
                "desktopGuide.openPermissions"
            }
            (_, GuideAction::Authorize(_)) => "desktopGuide.authorize",
            (Recognition | Polish, _) => "desktopGuide.checkConfig",
            (Shortcut, _) => "desktopGuide.keepShortcut",
            _ => "desktopGuide.next",
        };
        let mut actions = vec![];
        if current != Welcome {
            actions.push(u.button("desktopGuide.back", Button::Secondary, |d| {
                d.lifecycle(LifecycleCommand::NavigateGuide(GuideMove::Back))
            }));
        }
        actions.push(u.col(vec![]).grow());
        let split = side.is_some();
        let mut left = vec![];
        if !split && current != Welcome {
            left.push(u.button("desktopGuide.later", Button::Ghost, |d| {
                d.lifecycle(LifecycleCommand::NavigateGuide(GuideMove::Later))
            }))
        }
        actions.push(
            u.button(next, Button::Primary, Self::continue_guide)
                .active_if(!state.pending && state.action != GuideAction::Blocked)
                .height(42.)
                .style(|l| l.min_width = Some(150.))
                .round(22.),
        );
        let mut panels = vec![u.col(detail).gap(17.).grow()];
        panels.extend(side);
        let step_number = state.steps.iter().position(|s| *s == current).unwrap_or(0) + 1;
        let mut dots: Vec<_> = state
            .steps
            .iter()
            .map(|&step| {
                let active = step == current;
                u.passive(
                    if active {
                        heading(copy(step).0)
                    } else {
                        String::new()
                    },
                    Kind::Group(Axis::Column, vec![]),
                )
                .size(if active { 18. } else { 6. }, 6.)
                .round(3.)
                .fill(if active {
                    u.p.ink
                } else if state.done.contains(&step) {
                    u.p.secondary
                } else {
                    u.p.line
                })
            })
            .collect();
        dots.push(
            u.text(
                format!("{step_number} / {}", state.steps.len()),
                11.,
                Weight::Regular,
                u.p.muted,
            )
            .width(48.),
        );
        let footer = u
            .row(vec![
                u.row(left).grow(),
                u.row(dots).gap(6.),
                u.row(vec![
                    self.language_picker(u)
                        .width(146.)
                        .style(|l| l.hide_label = true),
                ])
                .grow()
                .justify(Justify::End),
            ])
            .gap(16.)
            .pad(23., 32.);
        let height = (u.env.height - 330.).clamp(160., 370.);
        let mut center = vec![
            u.col(vec![u.row(panels).gap(38.).wrap()])
                .justify(Justify::Center)
                .height(height)
                .scroll(("guide-detail", step_number))
                .style(|l| l.grow = false),
            u.row(actions).gap(10.).height(43.),
        ];
        center.extend(self.toast_control(u));
        let center = u
            .col(center)
            .gap(16.)
            .width((u.env.width - 64.).min(if split { 960. } else { 600. }));
        u.col(vec![
            u.row(top).style(|l| {
                l.padding = [
                    match u.env.platform {
                        Platform::MacOS => 44.,
                        Platform::Windows => 24.,
                        Platform::Linux => 16.,
                    },
                    32.,
                    12.,
                    32.,
                ]
            }),
            u.col(vec![center])
                .align(Align::Center)
                .justify(Justify::Center)
                .scroll("guide"),
            footer,
        ])
    }
}
