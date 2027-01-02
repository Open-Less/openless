use super::*;
use crate::{MotionCue, MotionKind, MotionProfile, std::panic::Location};
use gpui::{
    App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId, PaintTransform,
    Pixels, point, size,
};

struct Entrance {
    body: AnyElement,
    cue: MotionCue,
    profile: Rc<MotionProfile>,
    elapsed: f32,
    scale: crate::Scale,
}

impl Style {
    pub(in crate::renderer::paint) fn transition(
        &self,
        id: Id,
        cue: MotionCue,
        body: AnyElement,
    ) -> AnyElement {
        if !self.animated {
            return body;
        }
        let profile = self.profile.clone();
        let scale = self.scale;
        let duration = profile.duration(cue);
        let key = id ^ cue.epoch.rotate_right(17) ^ (cue.kind as u64).rotate_right(8);
        body.with_animation(
            ("motion", key),
            Animation::new(Duration::from_secs_f32(duration / 1000.)),
            move |body, phase| {
                Entrance {
                    body,
                    cue,
                    profile: profile.clone(),
                    elapsed: phase * duration,
                    scale,
                }
                .into_any_element()
            },
        )
        .into_any_element()
    }
}
impl Entrance {
    fn transform(&self, bounds: Bounds<Pixels>) -> Option<PaintTransform> {
        use MotionKind::*;
        let remaining = 1. - self.profile.progress(self.cue, self.elapsed);
        if remaining == 0. {
            return None;
        }
        let kind = self.cue.kind;
        let get = |key| self.profile.value(kind, key);
        let blend = |from| 1. - (1. - from) * remaining;
        let offset = |delta| px(self.scale.points(delta * remaining));
        let zero = px(0.);
        let mut pivot = bounds.center();
        let (x, y, sx, sy) = match kind {
            Menu => {
                pivot = bounds.origin;
                (
                    zero,
                    offset(-get("offset")),
                    blend(0.96),
                    blend(get("squash")),
                )
            }
            Submenu => (
                offset(-get("offset")),
                zero,
                blend(get("squash")),
                blend(0.98),
            ),
            Panel => (zero, offset(8.), blend(get("scale")), blend(get("scale"))),
            Preview => (zero, zero, blend(get("scale")), blend(get("scale"))),
            Toast => (zero, offset(-get("offset")), blend(0.96), blend(0.96)),
            Toolbar => (offset(get("slide")), zero, 1., 1.),
            Accordion => (zero, offset(-get("offset")), 1., 1.),
            Tooltip | List | Page => (zero, offset(get("offset")), 1., 1.),
        };
        Some(PaintTransform::new(
            pivot,
            size(sx, sy),
            point(x, y),
            1. - remaining.max(0.),
        ))
    }
}
impl IntoElement for Entrance {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Element for Entrance {
    type RequestLayoutState = ();
    type PrepaintState = Option<PaintTransform>;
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
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.body.request_layout(w, cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let transform = self.transform(bounds);
        w.with_paint_transform(transform, |w| self.body.prepaint(w, cx));
        transform
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        transform: &mut Self::PrepaintState,
        w: &mut Window,
        cx: &mut App,
    ) {
        w.with_paint_transform(*transform, |w| self.body.paint(w, cx));
    }
}
