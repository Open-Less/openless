use crate::window_manager;
use gpui::{prelude::*, *};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
struct Masks {
    current: Vec<[f32; 4]>,
    next: Vec<[f32; 4]>,
    scale: f32,
    controls: u8,
    first_controls: Option<(
        std::sync::Weak<openless_core::OpenLessBackend>,
        openless_core::SessionId,
    )>,
}

#[derive(Default, Clone)]
pub(super) struct Regions(Rc<RefCell<Masks>>);

impl Regions {
    pub(super) fn reuse_masks(&mut self, previous: &Self) {
        let pending = self.0.borrow_mut().first_controls.take();
        *self = previous.clone();
        self.0.borrow_mut().first_controls = pending;
    }

    pub(super) fn trace_first_controls(
        &self,
        core: &std::sync::Arc<openless_core::OpenLessBackend>,
        id: openless_core::SessionId,
    ) {
        self.0.borrow_mut().first_controls = Some((std::sync::Arc::downgrade(core), id));
    }

    // Only the two controls are interactive in a bare recording fixture.
    // Inspect the clipped hit regions that were actually sent to the OS.
    #[cfg(all(target_os = "macos", feature = "perf-bench"))]
    pub(super) fn measured_controls(&self, side: f32) -> [[f32; 4]; 2] {
        let masks = self.0.borrow();
        let mut controls: [[f32; 4]; 2] = masks
            .current
            .as_slice()
            .try_into()
            .expect("expected two clickable recording controls");
        controls.sort_by(|a, b| a[0].total_cmp(&b[0]));
        for [x, y, w, h] in controls {
            assert!(
                x >= 0. && y >= 0. && (w - side).abs() <= 1. && (h - side).abs() <= 1.,
                "clipped recording controls: {controls:?}"
            );
        }
        assert!(controls[0][0] + controls[0][2] < controls[1][0]);
        controls
    }

    pub fn mark(&self, view: Stateful<Div>) -> Stateful<Div> {
        self.mark_region(view, false)
    }

    pub(super) fn mark_control(&self, view: Stateful<Div>) -> Stateful<Div> {
        self.mark_region(view, true)
    }

    fn mark_region(&self, view: Stateful<Div>, control: bool) -> Stateful<Div> {
        let masks = self.0.clone();
        view.child(
            canvas(
                move |bounds, w, _| {
                    let r = w.visual_bounds(bounds.intersect(&w.content_mask().bounds));
                    if r.size.width > px(0.) && r.size.height > px(0.) {
                        let mut masks = masks.borrow_mut();
                        masks.controls += u8::from(control);
                        masks.next.push([
                            r.left().into(),
                            r.top().into(),
                            r.size.width.into(),
                            r.size.height.into(),
                        ]);
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
    }
    pub fn apply(&self, root: Div) -> Div {
        let masks = self.0.clone();
        root.on_children_prepainted(move |_, w, _| {
            let mut state = masks.borrow_mut();
            let Masks {
                current,
                next,
                scale,
                controls,
                first_controls,
            } = &mut *state;
            if *scale != w.scale_factor() || next != current {
                *scale = w.scale_factor();
                window_manager::set_overlay_regions(w, next);
                std::mem::swap(next, current);
            }
            next.clear();
            if std::mem::take(controls) == 2
                && let Some((core, id)) = first_controls.take()
                && let Some(core) = core.upgrade()
            {
                core.trace_main_dictation_controls(id);
            }
        })
    }
}
