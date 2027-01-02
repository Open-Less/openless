use super::*;
impl Desktop {
    pub(crate) fn toggle_motion(&mut self) {
        self.showcase.tuning = !self.showcase.tuning;
    }
    fn replay_motion(&mut self) {
        self.showcase.replay = self.new_id();
        match self.showcase.tab {
            MotionKind::Toast => self.toast("motion.toast", Tone::Success),
            MotionKind::List | MotionKind::Page => self.showcase.page = self.new_id(),
            MotionKind::Toolbar => {
                if !self.preview_capsule() {
                    self.toggle_capsule_preview()
                }
            }
            _ => {}
        }
    }
    pub(crate) fn with_tuning(&self, u: &Ui, root: Control) -> Control {
        if !self.showcase.tuning {
            return root;
        }
        let tab = self.showcase.tab;
        let profile = &self.showcase.motion;
        let label = |kind: MotionKind| u.t(&format!("motion.{}", kind.key()));
        let sample = u
            .text(label(tab), 11.5, Weight::Medium, u.p.blue)
            .pad(4., 8.)
            .fill(u.p.subtle)
            .round(8.)
            .style(|l| l.motion = Some(MotionCue::new(tab, self.showcase.replay)));
        let speed = u.segments(
            [("1x", false), ("0.25x", true)]
                .into_iter()
                .map(|(value, slow)| {
                    u.tap(
                        ("slow", slow),
                        value,
                        Kind::Segment {
                            active: profile.slow == slow,
                            compact: true,
                        },
                        move |d| {
                            d.showcase.motion.slow = slow;
                            d.replay_motion()
                        },
                    )
                })
                .collect(),
        );
        let header = u
            .row(vec![
                u.text(u.t("motion.title"), 13., Weight::Semibold, u.p.ink),
                sample,
                speed,
                u.button("motion.replay", Button::Secondary, Self::replay_motion)
                    .height(28.),
                u.button("motion.reset", Button::Secondary, move |d| {
                    d.showcase.motion.reset(tab);
                    d.replay_motion()
                })
                .height(28.)
                .active_if(profile.changed(tab)),
                u.icon("motion-copy", "common.copy", "copy", |d| {
                    d.effects.push(Effect::Copy(d.showcase.motion.tokens()))
                }),
                u.icon("motion-close", "common.close", "close", Self::toggle_motion),
            ])
            .gap(6.)
            .wrap();
        let tabs = u.segments(
            MotionKind::ALL
                .into_iter()
                .map(|kind| {
                    u.tap(
                        ("motion-tab", kind),
                        label(kind),
                        Kind::Segment {
                            active: tab == kind,
                            compact: true,
                        },
                        move |d| {
                            d.showcase.tab = kind;
                            d.showcase.replay = d.new_id()
                        },
                    )
                })
                .collect(),
        );
        let tabs = u.row(vec![tabs]).height(31.).style(|l| l.scroll_x = true);
        let mut controls = vec![];
        for row in profile.rows(tab) {
            let key = row.key;
            let name = u.t(&format!("motion.{key}"));
            let slider = u
                .live(
                    ("timing", tab, key),
                    &name,
                    Kind::Slider {
                        min: row.min,
                        max: row.max,
                        value: row.value,
                    },
                    move |d, event| {
                        if let Intent::Slide(_, value) = event {
                            d.showcase.motion.adjust(tab, key, value);
                            d.showcase.replay = d.new_id()
                        }
                    },
                )
                .grow()
                .height(24.)
                .style(|l| {
                    l.hide_label = true;
                    l.slider_default = Some(row.default)
                });
            controls.push(
                u.row(vec![
                    u.text(name, 12., Weight::Medium, u.p.text)
                        .width(86.)
                        .lines(1),
                    slider,
                    u.text(row.formatted, 12., Weight::Medium, u.p.text)
                        .typography(|t| t.tabular = true)
                        .pad(4., 7.)
                        .style(|l| l.min_width = Some(64.))
                        .round(6.)
                        .fill(u.p.surface),
                ])
                .height(30.),
            );
        }
        let curve = u
            .passive(profile.caption(tab), Kind::MotionCurve(tab))
            .height(86.);
        let panel = u
            .col(vec![
                header,
                tabs,
                u.col(controls).gap(4.).style(|l| l.min_height = Some(132.)),
                curve,
            ])
            .pad(12., 12.)
            .gap(12.)
            .fill(u.p.background)
            .round(16.)
            .width(436f32.min(u.env.width * 0.92))
            .style(|l| {
                l.position = Some([None, Some(16.), Some(16.), None]);
                l.occlude = true;
                l.shadow = true;
                l.border = true;
                l.motion = Some(MotionCue::new(MotionKind::Panel, 0))
            });
        u.passive("", Kind::Group(Axis::Stack, vec![root, panel]))
            .grow()
    }
}
