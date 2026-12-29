//! A vertical scroll viewport with paint-only edge cues and a draggable thumb.
//! The canvas is an absolute sibling, never a child of the scrolling content.
//! This also preserves ScrollHandle's child indices for keyboard navigation.
use super::{Palette, ScrollbarVisibility};
use crate::motion::{EASE_IN, MENU_EXIT_MS};
use gpui::{prelude::*, *};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

const REST: f32 = 4.;
const ACTIVE: f32 = 5.;
const HIT_WIDTH: f32 = 8.;
const INSET: f32 = HIT_WIDTH - ACTIVE;
const OVERFLOW_THRESHOLD: f32 = 1.5;
const MIN_THUMB: f32 = 24.;
const FADE_HEIGHT: f32 = 16.;
const IDLE: Duration = Duration::from_millis(800);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Auto,
    Always,
    Hidden,
}

fn resolve(visibility: ScrollbarVisibility, os_auto_hide: bool) -> Mode {
    match visibility {
        ScrollbarVisibility::System if os_auto_hide => Mode::Auto,
        ScrollbarVisibility::System | ScrollbarVisibility::Always => Mode::Always,
        ScrollbarVisibility::WhenScrolling => Mode::Auto,
        ScrollbarVisibility::Hidden => Mode::Hidden,
    }
}

#[derive(Clone, Copy, Debug)]
struct Track {
    viewport: f32,
    max: f32,
    offset: f32,
    travel: f32,
    length: f32,
}

impl Track {
    fn new(viewport: f32, max: f32, offset: f32) -> Option<Self> {
        if viewport <= 2. * INSET || max <= OVERFLOW_THRESHOLD {
            return None;
        }
        let rail = viewport - 2. * INSET;
        let length = (rail * viewport / (viewport + max)).max(MIN_THUMB.min(rail * 0.75));
        Some(Self {
            viewport,
            max,
            offset: offset.clamp(0., max),
            travel: rail - length,
            length,
        })
    }

    fn top(self) -> f32 {
        INSET + self.travel * (self.offset / self.max)
    }

    fn scroll_to(self, y: f32, grab: f32) -> f32 {
        let top = y - grab * self.length - INSET;
        (top / self.travel.max(f32::EPSILON)).clamp(0., 1.) * self.max
    }

    fn edges(self) -> [(f32, f32); 2] {
        [self.offset, self.max - self.offset].map(|distance| {
            let height = distance.min(FADE_HEIGHT).min(self.viewport * 0.25);
            let t = (distance / FADE_HEIGHT).clamp(0., 1.);
            (height, t * t * (3. - 2. * t))
        })
    }

    fn edge(self, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        let width = px(HIT_WIDTH).min(bounds.size.width);
        Bounds::new(
            point(bounds.right() - width, bounds.top()),
            size(width, bounds.size.height),
        )
    }
}

#[derive(Default)]
struct State {
    handle: ScrollHandle,
    last_offset: Option<f32>,
    last_scroll: Option<Instant>,
    wake: Option<Task<()>>,
    grab: Option<f32>,
    hovered: bool,
}

impl State {
    fn opacity(&self, mode: Mode, now: Instant, reduced: bool) -> f32 {
        if mode == Mode::Hidden {
            return 0.;
        }
        if mode == Mode::Always || self.hovered || self.grab.is_some() {
            return 1.;
        }
        let Some(last) = self.last_scroll else {
            return 0.;
        };
        let elapsed = now.saturating_duration_since(last);
        if elapsed < IDLE {
            return 1.;
        }
        if reduced {
            return 0.;
        }
        let t = (elapsed - IDLE).as_secs_f32() * 1000. / MENU_EXIT_MS;
        1. - EASE_IN.at(t.clamp(0., 1.))
    }

    fn update(&mut self, track: Option<Track>, mode: Mode, w: &Window, cx: &App) {
        let offset = track.map(|t| t.offset);
        let moved = self.last_offset.is_some() && self.last_offset != offset;
        self.last_offset = offset;
        if track.is_none() || mode == Mode::Hidden {
            self.hovered = false;
            self.grab = None;
        }
        if track.is_none() || mode != Mode::Auto {
            self.last_scroll = None;
            self.wake = None;
        } else if moved {
            self.last_scroll = Some(Instant::now());
            let view = w.current_view();
            // Dropping the previous task cancels its timer. A resting viewport
            // never needs an animation frame during the 800 ms grace period.
            self.wake = Some(w.spawn(cx, async move |cx| {
                cx.background_executor().timer(IDLE).await;
                let _ = cx.update(|_, cx| cx.notify(view));
            }));
        }
    }
}

enum Viewport {
    Column(Div, Option<ScrollHandle>),
    Uniform(UniformList, UniformListScrollHandle),
}

impl Viewport {
    fn handle(&self) -> Option<ScrollHandle> {
        match self {
            Self::Column(_, handle) => handle.clone(),
            Self::Uniform(_, handle) => Some(handle.0.borrow().base_handle.clone()),
        }
    }
}

/// Set height/flex on the frame. Columns take non-shrinking rows, while a
/// uniform list owns its viewport and virtualizes rows as usual.
#[derive(IntoElement)]
pub struct OverlayScroll {
    id: ElementId,
    frame: Div,
    content: Viewport,
    fit_content: bool,
    palette: Palette,
    background: Hsla,
}

impl OverlayScroll {
    pub fn new(id: impl Into<ElementId>, palette: Palette, content: Div) -> Self {
        Self::frame(id.into(), palette, Viewport::Column(content, None))
    }

    /// Paint over the list's own scroll handle. A second scrolling parent
    /// would reset the virtual offset before the list could measure its rows.
    pub fn uniform(
        id: impl Into<ElementId>,
        palette: Palette,
        list: UniformList,
        handle: UniformListScrollHandle,
    ) -> Self {
        Self::frame(id.into(), palette, Viewport::Uniform(list, handle))
    }

    fn frame(id: ElementId, palette: Palette, content: Viewport) -> Self {
        Self {
            id,
            frame: div()
                .relative()
                .flex()
                .flex_col()
                .min_w_0()
                .min_h_0()
                .size_full(),
            content,
            fit_content: false,
            palette,
            background: palette.bg,
        }
    }

    pub fn track_scroll(mut self, handle: &ScrollHandle) -> Self {
        if let Viewport::Column(_, tracked) = &mut self.content {
            *tracked = Some(handle.clone());
        }
        self
    }

    /// Use natural height until the enclosing flex layout or max_h limits it.
    pub fn fit_content(mut self) -> Self {
        self.fit_content = true;
        self.frame = self.frame.h_auto().flex_shrink();
        self
    }

    /// Match the color underneath the viewport for a seamless edge fade.
    pub fn surface(mut self, color: Hsla) -> Self {
        self.background = color;
        self
    }
}

impl Styled for OverlayScroll {
    fn style(&mut self) -> &mut StyleRefinement {
        self.frame.style()
    }
}

impl RenderOnce for OverlayScroll {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = w.with_global_id(self.id.clone(), |id, w| {
            w.with_element_state(id, |prior: Option<Rc<RefCell<State>>>, _| {
                let state = prior.unwrap_or_default();
                (state.clone(), state)
            })
        });
        let scroll = self
            .content
            .handle()
            .unwrap_or_else(|| state.borrow().handle.clone());
        let viewport = match self.content {
            Viewport::Column(column, _) => column
                .id(self.id)
                .w_full()
                .min_h_0()
                .when_else(
                    self.fit_content,
                    |d| d.h_auto().flex_shrink(),
                    |d| d.h_full(),
                )
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .into_any_element(),
            Viewport::Uniform(list, handle) => list
                .track_scroll(handle)
                .w_full()
                .min_h_0()
                .flex_1()
                .into_any_element(),
        };
        let mode = resolve(
            self.palette.scrollbar_visibility,
            cx.should_auto_hide_scrollbars(),
        );
        let pre_scroll = scroll.clone();
        let pre_state = state.clone();
        let overlay = canvas(
            move |bounds, w, cx| {
                let track = Track::new(
                    bounds.size.height.into(),
                    pre_scroll.max_offset().height.into(),
                    -f32::from(pre_scroll.offset().y),
                );
                pre_state.borrow_mut().update(track, mode, w, cx);
                let track = track?;
                let edge = (mode != Mode::Hidden)
                    .then(|| w.insert_hitbox(track.edge(bounds), HitboxBehavior::Normal));
                Some((track, edge))
            },
            move |bounds, layout, w, _| {
                let Some((track, edge)) = layout else {
                    return;
                };
                paint_edges(w, bounds, track, self.background);
                let Some(edge) = edge else {
                    return;
                };
                {
                    let mut data = state.borrow_mut();
                    data.hovered = edge.is_hovered(w);
                    let active = data.hovered || data.grab.is_some();
                    let reduced =
                        crate::capsule::reduced_motion() || crate::capsule::transitions_disabled();
                    let now = Instant::now();
                    let opacity = data.opacity(mode, now, reduced);
                    if !active
                        && opacity > 0.
                        && data
                            .last_scroll
                            .is_some_and(|last| now.saturating_duration_since(last) >= IDLE)
                    {
                        w.request_animation_frame();
                    }
                    if opacity > 0. {
                        let width = px(if active { ACTIVE } else { REST });
                        let color = self
                            .palette
                            .ink
                            .opacity(opacity * if active { 0.29 } else { 0.16 });
                        let thumb = Bounds::new(
                            point(
                                bounds.right() - width - px(INSET),
                                bounds.top() + px(track.top()),
                            ),
                            size(width, px(track.length)),
                        );
                        w.paint_quad(fill(thumb, color).corner_radii(width * 0.5));
                    }
                }
                register_input(w, edge, track, scroll, state);
            },
        )
        .absolute()
        .inset_0();
        self.frame.child(viewport).child(overlay)
    }
}

fn paint_edges(w: &mut Window, bounds: Bounds<Pixels>, track: Track, background: Hsla) {
    for (i, (height, amount)) in track.edges().into_iter().enumerate() {
        if amount == 0. {
            continue;
        }
        let height = px(height);
        let top = i == 0;
        let y = if top {
            bounds.top()
        } else {
            bounds.bottom() - height
        };
        let fade = linear_gradient(
            if top { 180. } else { 0. },
            linear_color_stop(background.opacity(0.92 * amount), 0.),
            linear_color_stop(background.opacity(0.), 1.),
        );
        let rect = Bounds::new(point(bounds.left(), y), size(bounds.size.width, height));
        w.paint_quad(fill(rect, fade));
    }
}

fn register_input(
    w: &mut Window,
    edge: Hitbox,
    track: Track,
    scroll: ScrollHandle,
    state: Rc<RefCell<State>>,
) {
    let view = w.current_view();
    let y0 = edge.top();
    let ratio = track.viewport / f32::from(edge.size.height).max(1.);
    let local_y = move |p: Point<Pixels>| f32::from(p.y - y0) * ratio;
    let down_state = state.clone();
    let hit = edge.id;
    w.on_mouse_event(move |event: &MouseDownEvent, phase, w, cx| {
        if phase != DispatchPhase::Capture
            || event.button != MouseButton::Left
            || !hit.is_hovered(w)
        {
            return;
        }
        let grab = (local_y(event.position) - track.top()) / track.length;
        if (0. ..=1.).contains(&grab) {
            down_state.borrow_mut().grab = Some(grab);
            cx.stop_propagation();
            cx.notify(view);
        }
    });
    let moving = state.clone();
    w.on_mouse_event(move |event: &MouseMoveEvent, phase, w, cx| {
        if phase != DispatchPhase::Capture {
            return;
        }
        let mut state = moving.borrow_mut();
        let hovered = edge.is_hovered(w);
        if hovered != state.hovered {
            state.hovered = hovered;
            cx.notify(view);
        }
        if let Some(grab) = state.grab {
            if event.dragging() {
                let y = -track.scroll_to(local_y(event.position), grab);
                scroll.set_offset(point(scroll.offset().x, px(y)));
                cx.stop_propagation();
            } else {
                state.grab = None;
            }
            cx.notify(view);
        }
    });
    w.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
        if phase == DispatchPhase::Capture
            && event.button == MouseButton::Left
            && state.borrow_mut().grab.take().is_some()
        {
            cx.stop_propagation();
            cx.notify(view);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{
        ACTIVE, IDLE, INSET, MIN_THUMB, Mode, REST, ScrollbarVisibility, State, Track, resolve,
    };
    use std::time::{Duration, Instant};

    #[test]
    fn uniform_overlay_shares_offsets_and_keeps_deferred_list_navigation() {
        use gpui::{ScrollStrategy, UniformListScrollHandle, div, point, px, uniform_list};
        let handle = UniformListScrollHandle::new();
        handle.scroll_to_item(37, ScrollStrategy::Top);
        let list = uniform_list("rows", 1_000, |range, _, _| range.map(|_| div()).collect());
        let overlay = super::OverlayScroll::uniform(
            "overlay",
            super::Palette::new(false),
            list,
            handle.clone(),
        );
        let scroll = overlay.content.handle().unwrap();
        scroll.set_offset(point(px(0.), px(-125.)));
        assert_eq!(handle.0.borrow().base_handle.offset().y, px(-125.));
        assert_eq!(
            handle
                .0
                .borrow()
                .deferred_scroll_to_item
                .unwrap()
                .item_index,
            37
        );
        handle
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(0.), px(-375.)));
        assert_eq!(scroll.offset().y, px(-375.));
    }

    #[test]
    fn system_delegates_and_explicit_choices_override_the_platform() {
        use ScrollbarVisibility::*;
        assert_eq!(resolve(System, true), Mode::Auto);
        assert_eq!(resolve(System, false), Mode::Always);
        for auto in [true, false] {
            assert_eq!(resolve(Always, auto), Mode::Always);
            assert_eq!(resolve(WhenScrolling, auto), Mode::Auto);
            assert_eq!(resolve(Hidden, auto), Mode::Hidden);
        }
        assert_eq!((REST, ACTIVE), (4., 5.));
    }

    #[test]
    fn auto_hide_waits_without_frames_and_drag_and_edge_win_until_release() {
        let now = Instant::now();
        let mut state = State::default();
        assert_eq!(state.opacity(Mode::Auto, now, false), 0.);
        assert_eq!(state.opacity(Mode::Always, now, false), 1.);
        state.last_scroll = Some(now);
        assert_eq!(IDLE, Duration::from_millis(800));
        assert_eq!(state.opacity(Mode::Auto, now + IDLE, false), 1.);
        assert_eq!(state.opacity(Mode::Auto, now + IDLE, true), 0.);
        let fading = state.opacity(Mode::Auto, now + IDLE + Duration::from_millis(60), false);
        assert!(fading > 0. && fading < 1.);
        let later = now + Duration::from_secs(1);
        assert_eq!(state.opacity(Mode::Auto, later, false), 0.);
        state.hovered = true;
        assert_eq!(state.opacity(Mode::Auto, later, false), 1.);
        state.hovered = false;
        state.grab = Some(0.5);
        assert_eq!(state.opacity(Mode::Auto, later, false), 1.);
        assert_eq!(state.opacity(Mode::Hidden, later, false), 0.);
    }

    #[test]
    fn drag_round_trips_at_all_positions_and_clamps_outside_the_viewport() {
        for viewport in [8., 36., 160., 400.] {
            for max in [1.51, 75., 1200., 100_000.] {
                for fraction in [0., 0.25, 0.5, 0.75, 1.] {
                    let track = Track::new(viewport, max, fraction * max).unwrap();
                    assert!(
                        track.top() >= INSET
                            && track.top() + track.length <= viewport - INSET + 0.01
                    );
                    for grab in [0., 0.25, 1.] {
                        let back = track.scroll_to(track.top() + grab * track.length, grab);
                        assert!((back - track.offset).abs() <= max * 0.0001 + 0.001);
                        assert_eq!(track.scroll_to(-200., grab), 0.);
                        assert_eq!(track.scroll_to(viewport + 100., grab), max);
                    }
                }
            }
        }
        assert_eq!(Track::new(200., 100_000., 0.).unwrap().length, MIN_THUMB);
    }

    #[test]
    fn fades_only_hint_at_available_content_and_disappear_smoothly_at_bounds() {
        for max in [0., 0.01, 0.5, 1., 1.5] {
            assert!(Track::new(200., max, 0.).is_none());
        }
        assert!(Track::new(0., 100., 20.).is_none());
        let edges = |offset| Track::new(200., 400., offset).unwrap().edges();
        assert_eq!(edges(-5.), [(0., 0.), (16., 1.)]);
        assert_eq!(edges(100.), [(16., 1.), (16., 1.)]);
        assert_eq!(edges(405.), [(16., 1.), (0., 0.)]);
        assert_eq!(edges(8.), [(8., 0.5), (16., 1.)]);
        assert_eq!(edges(392.), [(16., 1.), (8., 0.5)]);
        let short = Track::new(200., 2., 0.).unwrap().edges();
        assert_eq!(short[1].0, 2.);
        assert!(short[1].1 > 0. && short[1].1 < 0.05);
    }

    #[test]
    fn hit_target_contains_the_thumb_and_leaves_controls_clear() {
        use gpui::{Bounds, point, px, size};
        let track = Track::new(230., 400., 0.).unwrap();
        let viewport = Bounds::new(point(px(34.), px(10.)), size(px(344.), px(230.)));
        let hit = track.edge(viewport);
        assert_eq!(hit.right(), viewport.right());
        assert_eq!(hit.size.width, px(8.));
        assert!(hit.left() <= viewport.right() - px(ACTIVE + INSET));
        assert!(!hit.contains(&point(viewport.right() - px(9.), hit.center().y)));
    }
}
