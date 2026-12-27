use crate::window_manager;
use gpui::{prelude::*, *};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
struct Masks {
    current: Vec<[f32; 4]>,
    next: Vec<[f32; 4]>,
    scale: f32,
}

#[derive(Default, Clone)]
pub(super) struct Regions(Rc<RefCell<Masks>>);

impl Regions {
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
        let masks = self.0.clone();
        view.child(
            canvas(
                move |bounds, w, _| {
                    let r = w.visual_bounds(bounds.intersect(&w.content_mask().bounds));
                    if r.size.width > px(0.) && r.size.height > px(0.) {
                        masks.borrow_mut().next.push([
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
            } = &mut *state;
            if *scale != w.scale_factor() || next != current {
                *scale = w.scale_factor();
                window_manager::set_overlay_regions(w, next);
                std::mem::swap(next, current);
            }
            next.clear();
        })
    }
}
