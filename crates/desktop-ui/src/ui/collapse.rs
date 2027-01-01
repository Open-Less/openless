use crate::motion::{self, DURATION_MD_EXIT_MS, EASE_IN, EASE_IN_OUT};
use gpui::{
    AnyElement, App, ElementId, IntoElement, Pixels, RenderOnce, Window, div, prelude::*, px,
};
use std::{cell::Cell, rc::Rc, time::Instant};

#[derive(Default)]
struct Collapse {
    started: Option<Instant>,
    finished: bool,
    height: Rc<Cell<Option<Pixels>>>,
}

#[derive(Debug, PartialEq)]
struct Pose {
    height: f32,
    opacity: f32,
    complete: bool,
}

impl Collapse {
    fn step(&mut self, deleting: bool, now: Instant, reduced: bool) -> Pose {
        if !deleting {
            self.started = None;
            self.finished = false;
            return Pose {
                height: 1.,
                opacity: 1.,
                complete: false,
            };
        }
        let start = *self.started.get_or_insert(now);
        let ms = now.saturating_duration_since(start).as_secs_f32()
            * 1000.
            * motion::config().effective_speed();
        let done = reduced || self.finished || ms >= DURATION_MD_EXIT_MS;
        let complete = done && !self.finished;
        self.finished = done;
        if done {
            return Pose {
                height: 0.,
                opacity: 0.,
                complete,
            };
        }
        let fade = (ms / 100.).clamp(0., 1.);
        let collapse = ((ms - 20.) / (DURATION_MD_EXIT_MS - 20.)).clamp(0., 1.);
        Pose {
            height: 1. - EASE_IN_OUT.at(collapse),
            opacity: 1. - EASE_IN.at(fade),
            complete: false,
        }
    }
}

type Completion = Box<dyn FnOnce(&mut Window, &mut App)>;

/// Keep the row (including its bottom spacing) mounted until on_collapsed
/// removes its visual placeholder. Persist the user's delete independently,
/// so navigating away cannot cancel the underlying operation.
#[derive(IntoElement)]
pub struct ListDeleteCollapse {
    id: ElementId,
    deleting: bool,
    body: AnyElement,
    on_collapsed: Completion,
}

impl ListDeleteCollapse {
    pub fn new(
        id: impl Into<ElementId>,
        deleting: bool,
        row: impl IntoElement,
        on_collapsed: impl FnOnce(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            deleting,
            body: row.into_any_element(),
            on_collapsed: Box::new(on_collapsed),
        }
    }
}

impl RenderOnce for ListDeleteCollapse {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let reduced = crate::capsule::reduced_motion() || crate::capsule::transitions_disabled();
        w.with_global_id(self.id, |id, w| {
            w.with_element_state(id, |prior: Option<Collapse>, w| {
                let mut state = prior.unwrap_or_default();
                let pose = state.step(self.deleting, Instant::now(), reduced);
                let mut clip = div()
                    .relative()
                    .w_full()
                    .min_h_0()
                    .flex_shrink_0()
                    .overflow_hidden();
                if state.finished {
                    if pose.complete {
                        w.defer(cx, self.on_collapsed);
                    }
                    return (clip.h(px(0.)), state);
                }
                let measured = state.height.clone();
                if self.deleting {
                    if let Some(height) = measured.get() {
                        clip = clip.h(height * pose.height);
                    }
                    w.request_animation_frame();
                }
                let row = div()
                    .w_full()
                    .flex_shrink_0()
                    .opacity(pose.opacity)
                    .child(self.body);
                let clip = clip
                    .child(row)
                    .on_children_prepainted(move |children, _, _| {
                        if let Some(row) = children.first() {
                            measured.set(Some(row.size.height));
                        }
                    })
                    .when(self.deleting, |d| {
                        d.child(div().absolute().inset_0().occlude())
                    });
                (clip, state)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Collapse, Instant, Pose};
    use std::time::Duration;

    #[test]
    fn fades_before_the_gap_closes_and_completes_once() {
        let mut state = Collapse::default();
        let t = Instant::now();
        let mut last = state.step(true, t, false);
        for ms in 1..140 {
            let pose = state.step(true, t + Duration::from_millis(ms), false);
            assert!(pose.height <= last.height && pose.opacity <= last.opacity);
            assert!(!pose.complete);
            if ms == 110 {
                assert_eq!(pose.opacity, 0.);
                assert!(pose.height > 0.);
            }
            last = pose;
        }
        assert_eq!(
            state.step(true, t + Duration::from_millis(141), false),
            Pose {
                height: 0.,
                opacity: 0.,
                complete: true
            }
        );
        assert!(!state.step(true, t + Duration::from_secs(1), false).complete);
    }

    #[test]
    fn undo_restores_a_row_and_reduced_motion_skips_both_phases() {
        let mut state = Collapse::default();
        let t = Instant::now();
        state.step(true, t, false);
        let restored = state.step(false, t + Duration::from_millis(75), false);
        assert_eq!(
            restored,
            Pose {
                height: 1.,
                opacity: 1.,
                complete: false
            }
        );
        assert_eq!(
            state.step(true, t + Duration::from_secs(1), true),
            Pose {
                height: 0.,
                opacity: 0.,
                complete: true
            }
        );
        assert!(!state.step(true, t + Duration::from_secs(1), true).complete);
    }
}
