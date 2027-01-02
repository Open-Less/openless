//! Publish membership changes after all scroll masks and layout bounds are known.
use super::*;
use crate::std::{collections::BTreeSet, mem};

#[derive(Default)]
struct Frame {
    previous: BTreeSet<Id>,
    current: BTreeSet<Id>,
}
#[derive(Default, Clone)]
pub(in crate::renderer) struct Visible(Rc<RefCell<Frame>>);

impl Visible {
    pub(super) fn watch(&self, id: Id) -> impl IntoElement + use<> {
        let state = self.0.clone();
        canvas(
            move |bounds, w, _| {
                if w.content_mask().bounds.intersects(&bounds) {
                    state.borrow_mut().current.insert(id);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }
    pub(super) fn publish(&self, cx: &Context<Surface>) -> impl IntoElement + use<> {
        let state = self.0.clone();
        let owner = cx.weak_entity();
        canvas(
            move |_, _, app| {
                let mut frame = state.borrow_mut();
                if frame.current == frame.previous {
                    frame.current.clear();
                    return;
                }
                let outgoing = frame
                    .previous
                    .difference(&frame.current)
                    .copied()
                    .collect::<Vec<_>>();
                let incoming = frame
                    .current
                    .difference(&frame.previous)
                    .copied()
                    .collect::<Vec<_>>();
                frame.previous = mem::take(&mut frame.current);
                app.defer(move |cx| {
                    let _ = owner.update(cx, |surface, _| {
                        for id in outgoing {
                            (surface.intent)(Intent::Visibility(id, false));
                        }
                        for id in incoming {
                            (surface.intent)(Intent::Visibility(id, true));
                        }
                    });
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }
}
