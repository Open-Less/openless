use super::*;
use openless_desktop_ui_kit::{MediaState, TutorialClip};

#[derive(Default)]
pub(super) struct Player {
    pub expanded: bool,
    paused: bool,
    audible: bool,
    duration: u64,
    position: u64,
    seek: Option<(u64, u64)>,
    failed: bool,
}
impl Player {
    pub fn new(reduce_motion: bool) -> Self {
        Self {
            paused: reduce_motion,
            ..Default::default()
        }
    }
}
fn stamp(ms: u64) -> String {
    format!("{}:{:02}", ms / 60_000, (ms / 1000) % 60)
}
impl Desktop {
    fn tutorial_audio(&mut self, lesson: Lesson) {
        let state = &self.guide.player;
        self.effects
            .push(if state.audible && !state.paused && !state.failed {
                Effect::PlayTutorial {
                    lesson,
                    position_ms: state.position,
                }
            } else {
                Effect::StopTutorial
            })
    }
    fn toggle_tutorial(&mut self, lesson: Lesson) {
        self.guide.player.paused = !self.guide.player.paused;
        self.tutorial_audio(lesson)
    }
    pub(crate) fn suspend_tutorial(&mut self) {
        if matches!(
            self.guide.state.as_ref().and_then(|s| s.step),
            Some(
                GuideStep::TutorialAdvanced
                    | GuideStep::TutorialMaterials
                    | GuideStep::TutorialShortcut
            )
        ) {
            self.guide.player.paused = true;
            self.guide.player.audible = false;
            self.effects.push(Effect::StopTutorial);
        }
    }
    fn seek_tutorial(&mut self, lesson: Lesson, ms: u64) {
        let id = self.new_id();
        let p = &mut self.guide.player;
        p.position = ms.min(p.duration);
        p.seek = Some((id, p.position));
        p.failed = false;
        self.tutorial_audio(lesson)
    }
    pub(crate) fn expanded_tutorial(&self, u: &Ui) -> Option<Dialog> {
        if !self.guide.player.expanded {
            return None;
        }
        let step = self.guide.state.as_ref()?.step?;
        let clip = match step {
            GuideStep::TutorialShortcut => Lesson::Shortcut,
            GuideStep::TutorialAdvanced => Lesson::Advanced,
            GuideStep::TutorialMaterials => Lesson::Materials,
            _ => return None,
        };
        let id = identity("expanded-lesson");
        u.trap(id);
        u.dismiss(id, |d| d.guide.player.expanded = false);
        let width = (u.env.width - 72.).min((u.env.height - 96.) / 0.65).max(1.);
        Some(Dialog {
            id,
            title: u.t(copy(step).0),
            body: vec![self.tutorial(u, clip, width)],
        })
    }
    pub(super) fn tutorial(&self, u: &Ui, lesson: Lesson, width: f32) -> Control {
        let clip = match lesson {
            Lesson::Shortcut => TutorialClip::Shortcut,
            Lesson::Advanced => TutorialClip::Advanced,
            Lesson::Materials => TutorialClip::Materials,
        };
        let p = &self.guide.player;
        let key = match lesson {
            Lesson::Shortcut => "desktopGuide.tutorialShortcutBody",
            Lesson::Advanced => "desktopGuide.tutorialAdvancedTitle",
            Lesson::Materials => "desktopGuide.tutorialMaterialsTitle",
        };
        let video = u
            .live(
                ("lesson", key),
                u.t(key),
                Kind::Tutorial {
                    clip,
                    paused: p.paused,
                    seek: p.seek,
                },
                move |d, event| {
                    if let Intent::Media(_, status) = event {
                        let state = &mut d.guide.player;
                        match status {
                            MediaState::Failed => {
                                state.failed = true;
                                d.effects.push(Effect::StopTutorial)
                            }
                            MediaState::Progress {
                                position_ms,
                                duration_ms,
                            } => {
                                let looped = position_ms < state.position;
                                state.position = position_ms;
                                state.duration = duration_ms;
                                state.failed = false;
                                if looped && state.audible && !state.paused {
                                    d.tutorial_audio(lesson)
                                }
                            }
                        }
                    }
                },
            )
            .style(|l| l.position = Some([Some(0.); 4]));
        let mut layers = vec![video];
        let group = identity("guide-media");
        if p.failed {
            layers.push(
                u.col(vec![
                    u.glyph("video-off", 24., 0xffffff),
                    u.text(
                        u.t("emptyStates.failed.videoTitle"),
                        14.,
                        Weight::Medium,
                        0xffffff,
                    ),
                    u.button("emptyStates.tryAgain", Button::Secondary, move |d| {
                        d.seek_tutorial(lesson, 0)
                    }),
                ])
                .grow()
                .justify(Justify::Center)
                .align(Align::Center)
                .fill(0x16161a),
            );
        } else {
            let (play, icon) = if p.paused {
                ("desktopGuide.play", "play")
            } else {
                ("desktopGuide.pause", "pause")
            };
            let mut center = vec![];
            if p.duration == 0 {
                center.push(
                    u.passive(u.t("common.loading"), Kind::Spinner)
                        .size(18., 18.)
                        .style(|l| l.tint = Some(0xffffff)),
                )
            } else if p.paused {
                center.push(
                    u.row(vec![u.glyph("play", 20., 0xffffff)])
                        .size(48., 48.)
                        .justify(Justify::Center)
                        .round(24.)
                        .fill(0x141418)
                        .style(|l| l.fill_opacity = 0.72),
                );
            }
            layers.push(
                u.tap(
                    "video-surface",
                    u.t(play),
                    Kind::ActionGroup(Axis::Row, center),
                    move |d| d.toggle_tutorial(lesson),
                )
                .style(|layout| layout.pointer_fill = false)
                .grow()
                .align(Align::Center)
                .justify(Justify::Center),
            );
            let button = |key: &'static str, glyph: &str, on: Box<dyn Fn(&mut Desktop)>| {
                u.tap(
                    key,
                    u.t(key),
                    Kind::ActionGroup(Axis::Row, vec![u.glyph(glyph, 14., 0xffffff)]),
                    on,
                )
                .size(26., 26.)
                .align(Align::Center)
                .justify(Justify::Center)
                .round(13.)
                .tooltip(u.t(key))
                .style(|l| l.hover = Some(0x404044))
            };
            let timeline = u
                .live(
                    "lesson-seek",
                    u.t("desktopGuide.seek"),
                    Kind::Timeline {
                        position_ms: p.position,
                        duration_ms: p.duration,
                    },
                    move |d, event| {
                        if let Intent::Seek(_, ms) = event {
                            d.seek_tutorial(lesson, ms)
                        }
                    },
                )
                .grow()
                .height(26.)
                .active_if(p.duration != 0);
            let controls = u
                .row(vec![
                    button(play, icon, Box::new(move |d| d.toggle_tutorial(lesson))),
                    timeline,
                    u.text(
                        format!("{} / {}", stamp(p.position), stamp(p.duration)),
                        11.,
                        Weight::Medium,
                        0xffffff,
                    )
                    .typography(|s| {
                        s.tabular = true;
                        s.nowrap = true
                    })
                    .style(|l| l.min_width = Some(68.)),
                    button(
                        if p.audible {
                            "desktopGuide.mute"
                        } else {
                            "desktopGuide.unmute"
                        },
                        if p.audible { "volume" } else { "silent" },
                        Box::new(move |d| {
                            d.guide.player.audible = !d.guide.player.audible;
                            d.tutorial_audio(lesson)
                        }),
                    ),
                    button(
                        if p.expanded {
                            "desktopGuide.collapse"
                        } else {
                            "desktopGuide.expand"
                        },
                        if p.expanded { "collapse" } else { "expand" },
                        Box::new(|d| d.guide.player.expanded = !d.guide.player.expanded),
                    ),
                ])
                .gap(8.)
                .pad(0., 8.)
                .height(36.)
                .fill(0x141418)
                .round(12.)
                .style(|l| {
                    l.fill_opacity = 0.76;
                    l.position = Some([None, Some(8.), Some(8.), Some(8.)]);
                    if !p.paused {
                        l.show_on_hover = Some(group)
                    }
                });
            layers.push(controls)
        }
        if p.expanded {
            layers.push(
                u.tap(
                    "close-tutorial",
                    u.t("common.close"),
                    Kind::ActionGroup(Axis::Row, vec![u.glyph("x", 16., 0xffffff)]),
                    |d| d.guide.player.expanded = false,
                )
                .size(32., 32.)
                .align(Align::Center)
                .justify(Justify::Center)
                .round(16.)
                .fill(0x141418)
                .style(|l| {
                    l.fill_opacity = 0.76;
                    l.position = Some([Some(12.), Some(12.), None, None])
                }),
            );
        }
        u.col(layers)
            .size(width, width * 0.65)
            .gap(0.)
            .fill(0x16161a)
            .round(20.)
            .style(|l| {
                l.clip = true;
                l.hover_group = Some(group)
            })
    }
}
