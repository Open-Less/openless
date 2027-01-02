//! Reveal a requested row or focused field using its actual layout, including fields
//! nested inside sections and dialogs. The first paint has no previous bounds.
use super::*;
use crate::std::{cell::Cell, panic::Location};
use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
    Pixels, ScrollHandle, px,
};

pub(super) struct Reveal {
    target_id: Id,
    parents: Vec<Id>,
    target: Rc<Cell<Option<LayoutId>>>,
}

impl Reveal {
    pub(super) fn new(target_id: Id, ui: &Interface) -> Self {
        Self {
            target_id,
            parents: ui.reveal_path().into_iter().map(|(id, _)| id).collect(),
            target: Default::default(),
        }
    }
}

impl Surface {
    pub(super) fn track(&self, id: Option<Id>, child: AnyElement) -> AnyElement {
        let Some(pass) = &self.reveal else {
            return child;
        };
        let scroll = match id {
            Some(id) if id == pass.target_id => None,
            Some(id) if pass.parents.contains(&id) => self.scrolls.get(&id).cloned(),
            None => Some(if self.ui.scene.dialog.is_some() {
                self.dialog_scroll.clone()
            } else {
                self.page_scroll.clone()
            }),
            _ => return child,
        };
        Tracked {
            child,
            scroll,
            target: pass.target.clone(),
        }
        .into_any_element()
    }
}

struct Tracked {
    child: AnyElement,
    target: Rc<Cell<Option<LayoutId>>>,
    scroll: Option<ScrollHandle>,
}
impl IntoElement for Tracked {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Element for Tracked {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let layout = self.child.request_layout(window, cx);
        if self.scroll.is_none() {
            self.target.set(Some(layout));
        }
        (layout, ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(scroll) = &self.scroll
            && let Some(id) = self.target.get()
        {
            let item = window.layout_bounds(id);
            let mut offset = scroll.offset();
            let margin = px(4.);
            if item.top() + offset.y < bounds.top() + margin {
                offset.y = bounds.top() + margin - item.top();
            } else if item.bottom() + offset.y > bounds.bottom() - margin {
                offset.y = bounds.bottom() - margin - item.bottom();
            }
            scroll.set_offset(offset);
        }
        self.child.prepaint(window, cx);
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}
