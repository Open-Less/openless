use super::*;
use crate::std::panic::Location;
use crate::{Dialog, DialogStyle};
use gpui::{
    App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId, Pixels, point,
};

/// Actual rendered positions in the owning window. No screen coordinates or
/// estimates based on text length flow back into the view layer.
#[derive(Clone, Default)]
pub(in crate::renderer) struct Anchors(Rc<RefCell<HashMap<Id, Bounds<Pixels>>>>);
impl Anchors {
    pub(super) fn measure(&self, id: Id) -> impl IntoElement + use<> {
        let anchors = self.0.clone();
        canvas(
            move |bounds, _, _| {
                anchors.borrow_mut().insert(id, bounds);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }
    pub(super) fn begin_frame(&self) {
        self.0.borrow_mut().clear();
    }
    fn bounds(&self, id: Id, w: &Window) -> Bounds<Pixels> {
        self.0
            .borrow()
            .get(&id)
            .copied()
            .unwrap_or_else(|| Bounds::new(w.mouse_position(), Default::default()))
    }
}

// Buttons and menus may first appear in the same scene. Resolve the owner
// during prepaint, after its effective scroll and window offsets are known.
struct Positioned {
    anchors: Anchors,
    owner: Id,
    safe_top: Pixels,
    panel: AnyElement,
}
impl IntoElement for Positioned {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Element for Positioned {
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
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.panel.request_layout(w, cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        area: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        let owner = self.anchors.bounds(self.owner, w);
        let view = w.viewport_size();
        let available = view.height - px(8.);
        let lower = owner.bottom() + px(4.);
        let upper = owner.top() - px(4.) - area.size.height;
        let y = if lower + area.size.height <= available {
            lower
        } else {
            upper
        };
        let x = if owner.left() + area.size.width + px(8.) <= view.width {
            owner.left()
        } else {
            owner.right() - area.size.width
        };
        let origin = point(
            x.min(view.width - area.size.width - px(8.)).max(px(8.)),
            y.min(available - area.size.height).max(self.safe_top),
        );
        w.with_element_offset(origin - area.origin, |w| self.panel.prepaint(w, cx));
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        self.panel.paint(w, cx);
    }
}

impl Surface {
    fn place_menu(
        &self,
        anchor: Id,
        width: Pixels,
        panel: Stateful<Div>,
        w: &Window,
    ) -> AnyElement {
        let viewport = w.viewport_size();
        let safe_top = if cfg!(target_os = "macos") && !self.overlay {
            px(40.)
        } else {
            px(8.)
        };
        let width = width.min(viewport.width - px(16.)).max(px(1.));
        let limit = (viewport.height - safe_top - px(8.))
            .min(px(480.))
            .max(px(1.));
        Positioned {
            anchors: self.anchors.clone(),
            owner: anchor,
            safe_top,
            panel: panel.absolute().w(width).max_h(limit).into_any_element(),
        }
        .into_any_element()
    }

    pub(super) fn dialog_layer(
        &self,
        dialog: &Dialog,
        s: &Style,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = self.ui.scene.dialog_style;
        let id = dialog.id;
        let viewport = w.viewport_size();
        let shade = match kind {
            DialogStyle::Drawer { .. } => color(0x03050a).opacity(if s.dark { 0.58 } else { 0.26 }),
            DialogStyle::Video => black().opacity(0.72),
            DialogStyle::Popover { .. } | DialogStyle::Pane => transparent_black(),
            _ => black().opacity(if s.dark { 0.46 } else { 0.25 }),
        };
        let mut layer = div()
            .id(("modal", id))
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(shade)
            .on_click(cx.listener(|this, _, w, cx| this.send(Input::Key(Key::Escape), w, cx)));
        let panel = div()
            .id(("dialog", id))
            .occlude()
            .flex()
            .flex_col()
            .on_click(|_, _, cx| cx.stop_propagation());
        let panel = match kind {
            DialogStyle::Popover { anchor, width } => {
                let menu = s
                    .panel()
                    .id(("popover", id))
                    .occlude()
                    .overflow_y_scroll()
                    .track_scroll(&self.dialog_scroll)
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(self.stack(&dialog.body, true, s, w, cx));
                return layer
                    .child(self.place_menu(anchor, s.dp(width), menu, w))
                    .into_any_element();
            }
            DialogStyle::Sheet { .. }
            | DialogStyle::Preview { .. }
            | DialogStyle::Pane
            | DialogStyle::Drawer { .. }
            | DialogStyle::Video => {
                let pane = match kind {
                    DialogStyle::Sheet { width, height } => panel
                        .w(s.dp(width).min(viewport.width * 0.92))
                        .h(s.dp(height).min(viewport.height * 0.88))
                        .bg(rgb(s.p.background))
                        .rounded(s.dp(32.))
                        .border_1()
                        .border_color(s.hairline())
                        .shadow_xl(),
                    DialogStyle::Preview { width, max_height } => panel
                        .w(s.dp(width).min(viewport.width * 0.92))
                        .h(s.dp(max_height).min(viewport.height * 0.84))
                        .bg(rgb(s.p.background))
                        .rounded(s.dp(32.))
                        .shadow_xl(),
                    DialogStyle::Pane => {
                        layer = layer.pl(s.dp(226.));
                        panel.size_full().bg(rgb(s.p.card))
                    }
                    DialogStyle::Drawer { width } => {
                        layer = layer.p(px(16.)).justify_end();
                        panel
                            .h_full()
                            .w(s.dp(width))
                            .max_w_full()
                            .bg(rgb(s.p.card))
                            .rounded(s.dp(32.))
                            .shadow_xl()
                    }
                    _ => {
                        let width = (viewport.width - px(72.))
                            .min((viewport.height - px(96.)) / 0.65)
                            .max(px(1.));
                        panel.w(width).h(width * 0.65).rounded(s.dp(16.))
                    }
                };
                self.compose(
                    pane.overflow_hidden(),
                    (Axis::Column, &dialog.body),
                    true,
                    s,
                    w,
                    cx,
                )
            }
            DialogStyle::Centered | DialogStyle::Confirm | DialogStyle::Form { .. } => {
                let width = match kind {
                    DialogStyle::Form { width } => width,
                    DialogStyle::Confirm => 380.,
                    _ => 480.,
                };
                let compact = matches!(kind, DialogStyle::Confirm);
                let close = div()
                    .id(("close", id))
                    .cursor_pointer()
                    .rounded(s.dp(8.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(s.dp(28.))
                    .child(
                        gpui::svg()
                            .path("icons/close.svg")
                            .size(s.dp(15.))
                            .text_color(rgb(s.p.text)),
                    )
                    .hover(|el| el.bg(rgb(s.p.hover)))
                    .on_click(cx.listener(|this, _, w, cx| {
                        cx.stop_propagation();
                        this.send(Input::Key(Key::Escape), w, cx);
                    }));
                panel
                    .w(s.dp(width).min(viewport.width * 0.9))
                    .max_h(viewport.height * 0.9)
                    .overflow_y_scroll()
                    .track_scroll(&self.dialog_scroll)
                    .bg(rgb(s.p.popup))
                    .shadow_xl()
                    .rounded(s.dp(32.))
                    .p(s.dp(24.))
                    .gap(s.dp(16.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(s.dp(10.))
                            .child(
                                div()
                                    .font_family(s.fonts.title)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(s.dp(if compact { 16. } else { 18. }))
                                    .child(dialog.title.clone()),
                            )
                            .child(close),
                    )
                    .child(self.stack(&dialog.body, true, s, w, cx))
            }
        };
        let panel = if matches!(
            kind,
            DialogStyle::Centered
                | DialogStyle::Form { .. }
                | DialogStyle::Sheet { .. }
                | DialogStyle::Confirm
                | DialogStyle::Preview { .. }
        ) {
            let kind = if matches!(kind, DialogStyle::Preview { .. }) {
                crate::MotionKind::Preview
            } else {
                crate::MotionKind::Panel
            };
            s.transition(id, crate::MotionCue::new(kind, 0), panel.into_any_element())
        } else if s.animated {
            panel
                .with_animation(
                    ("enter", id),
                    Animation::new(Duration::from_millis(tokens::PANEL_MS)),
                    move |el, t| {
                        let progress = 1. - (1. - t).powi(3);
                        el.opacity(progress)
                            .relative()
                            .when(matches!(kind, DialogStyle::Drawer { .. }), |el| {
                                el.left(px(28. * (1. - progress)))
                            })
                    },
                )
                .into_any_element()
        } else {
            panel.into_any_element()
        };
        layer.child(self.track(None, panel)).into_any_element()
    }

    pub(super) fn open_choices(
        &self,
        s: &Style,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let id = self.ui.focused()?;
        let (_, highlight) = self.ui.search(id)?;
        let Some(Kind::Dropdown { selected, .. }) = self.ui.target() else {
            return None;
        };
        let p = s.p;
        let rect = self.anchors.bounds(id, w);
        let mut menu = s
            .panel()
            .id(("choices", id))
            .occlude()
            .track_scroll(&self.menu_scroll)
            .overflow_y_scroll()
            .gap(s.dp(2.))
            .p(s.dp(4.))
            .on_mouse_down_out(
                cx.listener(move |this, event: &gpui::MouseDownEvent, w, cx| {
                    if !rect.contains(&event.position) && this.ui.search(id).is_some() {
                        this.send(Input::Key(Key::Escape), w, cx);
                    }
                }),
            );
        for (row, (index, text)) in self.ui.options().into_iter().enumerate() {
            let chosen = *selected == Some(index);
            menu = menu.child(
                div()
                    .id(("choice", index))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(s.dp(8.))
                    .flex_none()
                    .cursor_pointer()
                    .text_size(s.dp(13.))
                    .rounded(s.dp(8.))
                    .px(s.dp(10.))
                    .min_h(s.dp(30.))
                    .py(s.dp(4.))
                    .when(row == highlight, |el| el.bg(rgb(p.active)))
                    .hover(move |el| el.bg(rgb(p.hover)))
                    .child(div().min_w_0().flex_1().truncate().child(text.to_owned()))
                    .when(chosen, |el| {
                        el.child(
                            gpui::svg()
                                .path("icons/check.svg")
                                .size(s.dp(13.))
                                .text_color(rgb(p.ink)),
                        )
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.send(Input::Choose(id, index), window, cx)
                    })),
            );
        }
        Some(self.place_menu(id, rect.size.width.max(s.dp(160.)), menu, w))
    }
}
