use gpui::{prelude::*, *};
use openless_capsule::motion::Ease;
use std::{
    cell::{Cell, RefCell},
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
    time::Instant,
};

mod timing;
pub(crate) mod tuning;
pub(crate) use timing::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuOrigin {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    BottomCenter,
    LeftCenter,
    RightCenter,
}

impl MenuOrigin {
    pub fn from_corner(corner: Corner) -> Self {
        match corner {
            Corner::TopLeft => Self::TopLeft,
            Corner::TopRight => Self::TopRight,
            Corner::BottomLeft => Self::BottomLeft,
            Corner::BottomRight => Self::BottomRight,
        }
    }

    #[allow(dead_code)]
    pub fn is_submenu(self) -> bool {
        matches!(self, Self::LeftCenter | Self::RightCenter)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Effect {
    Direct,
    Fade,
    Window,
    Accordion,
    Page(i8),
    Section(i8),
    Settings,
    Dialog,
    Preview(f32, f32),
    PreviewButtons,
    Backdrop,
    Drawer,
    DrawerContent,
    Notice,
    Menu(MenuOrigin),
    Badge,
    Satellite,
    Tooltip,
}

#[derive(Clone, Copy)]
struct Pose {
    hidden: f32,
    opacity: f32,
}

const SHOWN: Pose = Pose {
    hidden: 0.,
    opacity: 1.,
};
const HIDDEN: Pose = Pose {
    hidden: 1.,
    opacity: 0.,
};

impl Effect {
    fn duration(self, leaving: bool, cfg: &MotionConfig) -> f32 {
        use Effect::*;
        let raw = match (self, leaving) {
            (Direct, _) => return 0.,
            (Fade, _) => REDUCED,
            (Window, false) => DURATION_LG_MS,
            (Window, true) => DURATION_LG_EXIT_MS,
            (Accordion, false) => cfg.accordion_duration_ms + cfg.accordion_delay_ms,
            (Accordion, true) => cfg.accordion_collapse_ms(),
            (Page(_) | Settings, false) => cfg.page_duration_ms,
            (Page(_) | Settings, true) => PAGE_EXIT_MS,
            (Section(_), false) => SECTION_DURATION_MS,
            (Section(_), true) => SECTION_EXIT_MS,
            (Dialog, false) => PANEL_DURATION_MS,
            (Dialog | Backdrop, true) => PANEL_EXIT_MS,
            (Backdrop, false) => BACKDROP_DURATION_MS,
            (Preview(_, _), false) => PREVIEW_DURATION_MS,
            (Preview(_, _), true) => PREVIEW_EXIT_MS,
            (PreviewButtons, false) => PREVIEW_BUTTON_DELAY_MS + PREVIEW_BUTTON_DURATION_MS,
            (PreviewButtons, true) => DURATION_SM_EXIT_MS,
            (Drawer, false) => DRAWER_DURATION_MS,
            (Drawer, true) => DRAWER_EXIT_MS,
            (DrawerContent, false) => DRAWER_CONTENT_DELAY_MS + DURATION_SM_MS,
            (DrawerContent, true) => DURATION_SM_EXIT_MS,
            (Notice, false) => TOAST_DURATION_MS,
            (Notice, true) => TOAST_EXIT_MS,
            (Menu(_), false) => MENU_DURATION_MS,
            (Menu(_), true) => MENU_EXIT_MS,
            (Badge, false) => TOOLBAR_SURFACE_TRANSFORM_MS + cfg.toolbar_lag_ms,
            (Badge, true) => TOOLBAR_EXIT_MS,
            (Satellite, false) => DURATION_SM_MS,
            (Satellite, true) => DURATION_SM_EXIT_MS,
            (Tooltip, false) => cfg.tooltip_duration_ms,
            (Tooltip, true) => TOOLTIP_EXIT_MS,
        };
        cfg.scale_ms(raw)
    }

    fn progress(self, leaving: bool, ms: f32, cfg: &MotionConfig) -> (f32, f32) {
        use Effect::*;
        let duration = self.duration(leaving, cfg);
        let t = (ms / duration.max(1.)).clamp(0., 1.);
        let unscaled = ms * cfg.effective_speed();
        let movement = match (self, leaving) {
            (Direct, _) => 1.,
            (_, true) => EASE_IN.at(t),
            (Accordion, false) => {
                EASE_OUT.at((unscaled - cfg.accordion_delay_ms) / cfg.accordion_duration_ms.max(1.))
            }
            (PreviewButtons, false) => {
                EASE_OUT_STRONG
                    .at((unscaled - PREVIEW_BUTTON_DELAY_MS) / PREVIEW_BUTTON_DURATION_MS)
            }
            (DrawerContent, false) => {
                EASE_OUT_STRONG.at((unscaled - DRAWER_CONTENT_DELAY_MS) / DURATION_SM_MS)
            }
            (Badge, false) => {
                EASE_OUT.at((unscaled - cfg.toolbar_lag_ms) / TOOLBAR_SURFACE_TRANSFORM_MS)
            }
            (Notice, false) => EASE_TOAST_ENTER.at(t),
            (_, false) => EASE_OUT.at(t),
        };
        let opacity = match (self, leaving) {
            (Direct, _) => 1.,
            (Accordion, true) => {
                EASE_IN.at(unscaled / (cfg.accordion_collapse_ms() * 0.6).max(1.))
            }
            (_, true) => EASE_IN.at(t),
            (Accordion, false) => EASE_OUT.at(
                (unscaled - cfg.accordion_delay_ms) / (cfg.accordion_duration_ms * 0.6).max(1.),
            ),
            (Page(_) | Settings, false) => {
                EASE_OUT.at(unscaled / PAGE_OPACITY_MS.min(cfg.page_duration_ms).max(1.))
            }
            (Section(_), false) => EASE_OUT.at(unscaled / SECTION_OPACITY_MS),
            (Dialog, false) => EASE_OUT.at(unscaled / PANEL_OPACITY_MS),
            (Preview(_, _), false) => EASE_OUT.at(unscaled / PREVIEW_OPACITY_MS),
            (PreviewButtons, false) => {
                EASE_OUT_STRONG.at((unscaled - PREVIEW_BUTTON_DELAY_MS) / 140.)
            }
            (Drawer, false) => EASE_OUT.at(unscaled / (DRAWER_DURATION_MS * 0.6)),
            (DrawerContent, false) => {
                let p = EASE_OUT_STRONG.at((unscaled - DRAWER_CONTENT_DELAY_MS) / 140.);
                TOOLBAR_BUTTON_OPACITY_FROM + (1. - TOOLBAR_BUTTON_OPACITY_FROM) * p
            }
            (Notice, false) => EASE_OUT.at(unscaled / TOAST_OPACITY_MS),
            (Menu(_), false) => EASE_OUT.at(unscaled / MENU_OPACITY_MS),
            (Badge, false) => {
                EASE_OUT.at((unscaled - cfg.toolbar_lag_ms) / TOOLBAR_SURFACE_OPACITY_MS)
            }
            (Satellite, false) => EASE_OUT.at(unscaled / 140.),
            (Tooltip, false) => {
                EASE_OUT.at(unscaled / TOOLTIP_OPACITY_MS.min(cfg.tooltip_duration_ms).max(1.))
            }
            _ => movement.clamp(0., 1.),
        };
        (movement, opacity.clamp(0., 1.))
    }

    fn transform(
        self,
        pose: Pose,
        b: Bounds<Pixels>,
        w: &Window,
        cfg: &MotionConfig,
    ) -> Option<PaintTransform> {
        let t = pose.hidden;
        if t == 0. && pose.opacity == 1. {
            return None;
        }
        let unit = w.rem_size() / 16.;
        let mut pivot = b.center();
        let mut x = px(0.);
        let mut y = px(0.);
        let mut scale = size(1., 1.);
        let uniform = |v| size(v, v);
        match self {
            Self::Window => {
                y = unit * (8. * t);
                scale = uniform(1. - 0.008 * t);
            }
            Self::Accordion => {
                y = unit * (-cfg.accordion_offset * t);
            }
            Self::Page(dir) => {
                let sign = if dir == 0 { 1. } else { f32::from(dir) };
                y = unit * (cfg.page_offset * sign * t);
            }
            Self::Section(dir) => {
                let sign = if dir == 0 { 1. } else { f32::from(dir) };
                x = unit * (cfg.page_offset * sign * t);
            }
            Self::Dialog => {
                y = unit * (PANEL_OFFSET_Y * t);
                scale = uniform(1. - (1. - cfg.panel_start_scale) * t);
            }
            Self::Preview(ox, oy) => {
                let px_x = px(ox).clamp(b.left(), b.right());
                let px_y = px(oy).clamp(b.top(), b.bottom());
                pivot = point(px_x, px_y);
                scale = uniform(1. - (1. - cfg.preview_start_scale) * t);
            }
            Self::PreviewButtons => {
                scale = uniform(1. - (1. - PREVIEW_BUTTON_START_SCALE) * t);
            }
            Self::Notice => {
                y = unit * (-cfg.toast_offset * t);
                scale = uniform(1. - (1. - TOAST_START_SCALE) * t);
            }
            Self::Drawer => {
                x = (b.size.width + px(16.)) * t;
            }
            Self::DrawerContent => {
                x = unit * (cfg.toolbar_slide_px * t);
            }
            Self::Menu(origin) => match origin {
                MenuOrigin::TopLeft => {
                    pivot = point(b.left(), b.top());
                    y = unit * (-cfg.menu_offset * t);
                    scale = size(
                        1. - (1. - MENU_CROSS_SCALE) * t,
                        1. - (1. - cfg.menu_squash) * t,
                    );
                }
                MenuOrigin::TopRight => {
                    pivot = point(b.right(), b.top());
                    y = unit * (-cfg.menu_offset * t);
                    scale = size(
                        1. - (1. - MENU_CROSS_SCALE) * t,
                        1. - (1. - cfg.menu_squash) * t,
                    );
                }
                MenuOrigin::BottomLeft => {
                    pivot = point(b.left(), b.bottom());
                    y = unit * (cfg.menu_offset * t);
                    scale = size(
                        1. - (1. - MENU_CROSS_SCALE) * t,
                        1. - (1. - cfg.menu_squash) * t,
                    );
                }
                MenuOrigin::BottomRight => {
                    pivot = point(b.right(), b.bottom());
                    y = unit * (cfg.menu_offset * t);
                    scale = size(
                        1. - (1. - MENU_CROSS_SCALE) * t,
                        1. - (1. - cfg.menu_squash) * t,
                    );
                }
                MenuOrigin::BottomCenter => {
                    pivot = point(b.center().x, b.bottom());
                    y = unit * (cfg.menu_offset * t);
                    scale = size(
                        1. - (1. - MENU_CROSS_SCALE) * t,
                        1. - (1. - cfg.menu_squash) * t,
                    );
                }
                MenuOrigin::LeftCenter => {
                    pivot = point(b.left(), b.center().y);
                    x = unit * (-cfg.submenu_offset * t);
                    scale = size(
                        1. - (1. - cfg.submenu_squash) * t,
                        1. - (1. - SUBMENU_CROSS_SCALE) * t,
                    );
                }
                MenuOrigin::RightCenter => {
                    pivot = point(b.right(), b.center().y);
                    x = unit * (cfg.submenu_offset * t);
                    scale = size(
                        1. - (1. - cfg.submenu_squash) * t,
                        1. - (1. - SUBMENU_CROSS_SCALE) * t,
                    );
                }
            },
            Self::Badge => {
                y = px(-3. * t);
                scale = uniform(1. - 0.04 * t);
            }
            Self::Satellite => {
                pivot.y = b.bottom();
                y = px(if t < 0. { -24. * t } else { 26. * t });
                scale = size(
                    1. + if t < 0. { 0.08 * t } else { 0.16 * t },
                    1. + if t < 0. { 0.1 * t } else { 0.3 * t },
                );
            }
            Self::Tooltip => {
                y = unit * (cfg.tooltip_offset * t);
                scale = uniform(1. - (1. - TOOLTIP_START_SCALE) * t);
            }
            Self::Direct | Self::Fade | Self::Settings | Self::Backdrop => {}
        }
        Some(PaintTransform::new(pivot, scale, point(x, y), pose.opacity))
    }
}

type Recording = Rc<Cell<Option<(PaintRecording, Bounds<Pixels>)>>>;

struct Layer {
    id: u64,
    effect: Effect,
    started: Option<Instant>,
    from: Pose,
    painted: Pose,
    recording: Recording,
}

#[derive(Clone)]
struct Frame {
    recording: Recording,
    pose: Pose,
    effect: Effect,
}

impl Layer {
    fn replayable(&self, w: &Window) -> bool {
        let last = self.recording.take();
        let valid = last
            .as_ref()
            .is_some_and(|(recording, _)| w.can_replay_paint(recording));
        self.recording.set(last);
        valid && self.painted.opacity > 0.
    }

    fn retarget(&mut self, now: Instant, effect: Effect) {
        self.from = self.painted;
        self.started = Some(now);
        self.effect = effect;
    }

    fn frame(
        &mut self,
        now: Instant,
        leaving: bool,
        w: &Window,
        cfg: &MotionConfig,
    ) -> Option<Frame> {
        let ms = self.started.map_or(f32::INFINITY, |start| {
            now.saturating_duration_since(start).as_secs_f32() * 1000.
        });
        if ms >= self.effect.duration(leaving, cfg) {
            self.started = None;
            if leaving {
                return None;
            }
            self.painted = SHOWN;
        } else {
            let (motion, alpha) = self.effect.progress(leaving, ms, cfg);
            let target = if leaving {
                if matches!(
                    self.effect,
                    Effect::Page(_) | Effect::Section(_) | Effect::Satellite
                ) {
                    Pose {
                        hidden: -1.,
                        ..HIDDEN
                    }
                } else {
                    HIDDEN
                }
            } else {
                SHOWN
            };
            self.painted = Pose {
                hidden: self.from.hidden + (target.hidden - self.from.hidden) * motion,
                opacity: self.from.opacity + (target.opacity - self.from.opacity) * alpha,
            };
            w.request_animation_frame();
        }
        Some(Frame {
            pose: self.painted,
            effect: self.effect,
            recording: self.recording.clone(),
        })
    }
}

#[derive(Default)]
struct Layers {
    front: Option<Layer>,
    back: Option<Layer>,
}

#[derive(Default, Clone)]
pub struct Surface(Rc<RefCell<Layers>>);

impl Surface {
    pub fn show(
        &self,
        id: impl Hash,
        effect: Effect,
        content: impl IntoElement,
        window: &Window,
    ) -> AnyElement {
        let cfg = config();
        let existing = matches!(
            effect,
            Effect::Direct | Effect::Page(_) | Effect::Settings | Effect::Section(_)
        );
        let immediate = effect == Effect::Direct || crate::capsule::transitions_disabled();
        let effect = if immediate {
            Effect::Direct
        } else if crate::capsule::reduced_motion() {
            Effect::Fade
        } else {
            effect
        };
        let mut hash = DefaultHasher::new();
        id.hash(&mut hash);
        let id = hash.finish();
        let now = Instant::now();
        let mut state = self.0.borrow_mut();
        if switching(state.front.as_ref().map(|f| f.id), id) {
            let returning = if state.back.as_ref().is_some_and(|layer| layer.id == id) {
                state.back.take()
            } else {
                None
            };
            let prior = state.back.take();
            let current = state.front.take();
            state.back = [prior, current]
                .into_iter()
                .flatten()
                .filter(|layer| layer.replayable(window))
                .max_by(|a, b| a.painted.opacity.total_cmp(&b.painted.opacity))
                .map(|mut layer| {
                    layer.retarget(now, effect);
                    layer
                });
            let settled = existing && state.back.is_none();
            let mut next = returning.unwrap_or_else(|| Layer {
                id,
                effect,
                from: HIDDEN,
                painted: HIDDEN,
                started: None,
                recording: Default::default(),
            });
            if !settled {
                next.retarget(now, effect);
            }
            state.front = Some(next);
        }
        if immediate || (existing && state.back.as_ref().is_some_and(|l| !l.replayable(window))) {
            state.back = None;
            state.front.as_mut().unwrap().started = None;
        }
        let current = state
            .front
            .as_mut()
            .unwrap()
            .frame(now, false, window, &cfg)
            .unwrap();
        let back = state.back.as_mut().and_then(|old| {
            let mut frame = old.frame(now, true, window, &cfg)?;
            let remaining = 1. - current.pose.opacity;
            if remaining < 0.012 {
                return None;
            }
            frame.pose.opacity = frame.pose.opacity.min(remaining);
            old.painted.opacity = frame.pose.opacity;
            Some(frame)
        });
        if back.is_none() {
            state.back = None;
        }
        SurfaceElement {
            content: content.into_any_element(),
            current,
            back,
            cfg,
        }
        .into_any_element()
    }

    pub fn settle(&self, id: impl Hash, effect: Effect) {
        let mut hash = DefaultHasher::new();
        id.hash(&mut hash);
        let id = hash.finish();
        let mut state = self.0.borrow_mut();
        state.back = None;
        state.front = Some(Layer {
            id,
            effect,
            from: SHOWN,
            painted: SHOWN,
            started: None,
            recording: Default::default(),
        });
    }

    pub fn is_animating(&self) -> bool {
        let state = self.0.borrow();
        state.front.as_ref().is_some_and(|l| l.started.is_some())
            || state.back.as_ref().is_some_and(|l| l.started.is_some())
    }

    pub fn replay(&self, window: &Window) {
        let mut state = self.0.borrow_mut();
        if let Some(front) = state.front.as_mut() {
            front.from = HIDDEN;
            front.painted = HIDDEN;
            front.started = Some(Instant::now());
            window.request_animation_frame();
        }
    }

    pub fn hide(&self, window: &Window) -> Option<AnyElement> {
        let mut state = self.0.borrow_mut();
        if state.front.is_none() && state.back.is_none() {
            return None;
        }
        if crate::capsule::transitions_disabled() {
            *state = Layers::default();
            return None;
        }
        let cfg = config();
        let now = Instant::now();
        if let Some(mut front) = state.front.take() {
            front.retarget(now, front.effect);
            state.back = Some(front);
        }
        let Some(frame) = state
            .back
            .as_mut()
            .and_then(|layer| layer.frame(now, true, window, &cfg))
        else {
            state.back = None;
            return None;
        };
        Some(
            canvas(|_, _, _| (), move |_, _, w, _| frame.replay(w, &cfg))
                .absolute()
                .inset_0()
                .into_any_element(),
        )
    }
}

impl Frame {
    fn replay(&self, w: &mut Window, cfg: &MotionConfig) {
        if self.pose.opacity <= 0. {
            return;
        }
        let Some((prior, b)) = self.recording.take() else {
            return;
        };
        let transform = self.effect.transform(self.pose, b, w, cfg);
        let next = w.with_paint_transform(transform, |w| w.replay_paint(&prior));
        self.recording.set(next.map(|recording| (recording, b)));
    }
}

/// A [`Surface`] owns exactly one front layer. Rendering two different ids
/// through the same surface alternates the front layer on every frame, so each
/// retarget restarts the entry animation from `HIDDEN` and the content never
/// reaches opacity 1 (its controls stay invisible and unclickable). Callers
/// must use one stable id per surface, or one surface per control group.
fn switching(front: Option<u64>, id: u64) -> bool {
    front != Some(id)
}

struct SurfaceElement {
    content: AnyElement,
    current: Frame,
    back: Option<Frame>,
    cfg: MotionConfig,
}

impl IntoElement for SurfaceElement {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for SurfaceElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<PaintTransform>;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.content.request_layout(w, cx), ())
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
        let transform = self
            .current
            .effect
            .transform(self.current.pose, bounds, w, &self.cfg);
        w.with_paint_transform(transform, |w| self.content.prepaint(w, cx));
        transform
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        transform: &mut Self::PrepaintState,
        w: &mut Window,
        cx: &mut App,
    ) {
        if let Some(back) = &self.back {
            back.replay(w, &self.cfg);
        }
        let recording =
            w.record_paint(|w| w.with_paint_transform(*transform, |w| self.content.paint(w, cx)));
        self.current.recording.set(Some((recording, bounds)));
    }
}

#[derive(Default)]
pub struct Overlay {
    shade: Surface,
    pub panel: Surface,
}

impl Overlay {
    pub fn scrim(&self, color: Hsla, w: &Window) -> AnyElement {
        self.shade.show(
            (),
            Effect::Backdrop,
            div().absolute().inset_0().bg(color),
            w,
        )
    }

    pub fn fade_out(&self, w: &Window) -> Option<AnyElement> {
        let scrim = self.shade.hide(w);
        let panel = self.panel.hide(w);
        (scrim.is_some() || panel.is_some()).then(|| {
            div()
                .absolute()
                .inset_0()
                .children(scrim)
                .children(panel)
                .into_any_element()
        })
    }
}

#[derive(Default)]
pub struct Motion {
    pub drawer: Overlay,
    pub drawer_dock: Surface,
    pub dialog: Overlay,
    pub preview: Overlay,
    pub preview_close: Surface,
    pub preview_actions: Surface,
    pub page: Surface,
    pub screen: Surface,
    #[cfg(not(windows))]
    pub launch: Surface,
    pub previous: Option<(bool, bool)>,
    backdrop: Scalar,
}

#[derive(Default)]
pub struct Scalar {
    last: f32,
    target: f32,
    from: f32,
    start: Option<Instant>,
}

impl Scalar {
    pub fn at(value: f32) -> Self {
        Self {
            last: value,
            target: value,
            from: value,
            start: None,
        }
    }

    pub fn value(&mut self, target: f32, duration: f32, easing: Ease, w: &Window) -> f32 {
        let now = Instant::now();
        if (target - self.target).abs() > 0.0001 {
            self.from = self.last;
            self.target = target;
            self.start = Some(now);
        }
        let Some(start) = self.start else {
            return self.target;
        };
        let scaled = config().scale_ms(duration);
        let t = now.duration_since(start).as_secs_f32() * 1000. / scaled;
        if t >= 1. || crate::capsule::reduced_motion() || crate::capsule::transitions_disabled() {
            self.start = None;
            self.last = target;
        } else {
            self.last = self.from + (target - self.from) * easing.at(t);
            w.request_animation_frame();
        }
        self.last
    }
}

#[allow(dead_code)]
#[derive(Default)]
pub struct SpringScalar {
    last: f32,
    target: f32,
    from: f32,
    start: Option<Instant>,
}

#[allow(dead_code)]
impl SpringScalar {
    pub fn at(value: f32) -> Self {
        Self {
            last: value,
            target: value,
            from: value,
            start: None,
        }
    }

    pub fn value(&mut self, target: f32, spring: Spring, w: &Window) -> f32 {
        let now = Instant::now();
        if (target - self.target).abs() > 0.05 {
            self.from = self.last;
            self.target = target;
            self.start = Some(now);
        }
        let Some(start) = self.start else {
            return self.target;
        };
        let cfg = config();
        let ms = now.duration_since(start).as_secs_f32() * 1000.;
        if ms >= cfg.scale_ms(spring.settle_ms())
            || crate::capsule::reduced_motion()
            || crate::capsule::transitions_disabled()
        {
            self.start = None;
            self.last = target;
        } else {
            let p = spring.eval(ms * cfg.effective_speed());
            self.last = self.from + (target - self.from) * p;
            w.request_animation_frame();
        }
        self.last
    }
}

impl Motion {
    pub fn backdrop(&mut self, dimmed: bool, content: AnyElement, w: &Window) -> AnyElement {
        let amount =
            self.backdrop
                .value(dimmed as u8 as f32, BACKDROP_DURATION_MS, EASE_IN_OUT, w);
        if amount <= 0. {
            return content;
        }
        let scale = 1. - amount * (1. - BACKDROP_SCALE);
        Projected {
            content,
            scale,
            offset: Point::default(),
            alpha: 1.,
            bottom: false,
            blur: w.rem_size() * (BACKDROP_BLUR_PX * amount / 16.),
        }
        .into_any_element()
    }
}

pub fn project(
    content: impl IntoElement,
    scale: f32,
    offset: Point<Pixels>,
    alpha: f32,
    bottom: bool,
) -> AnyElement {
    let content = content.into_any_element();
    if scale == 1. && offset == Point::default() && alpha == 1. {
        return content;
    }
    Projected {
        content,
        scale,
        offset,
        alpha,
        bottom,
        blur: px(0.),
    }
    .into_any_element()
}

pub fn stagger(
    index: usize,
    elapsed_ms: f32,
    w: &Window,
    content: impl IntoElement,
) -> AnyElement {
    let content = content.into_any_element();
    if crate::capsule::transitions_disabled() {
        return content;
    }
    let cfg = config();
    let speed = cfg.effective_speed();
    let reduced = crate::capsule::reduced_motion();
    let dur = if reduced {
        REDUCED
    } else {
        cfg.list_duration_ms
    };
    let delay = if reduced {
        0.
    } else {
        (index as f32).min(LIST_STAGGER_CAP) * cfg.list_stagger_ms
    };
    let unscaled = elapsed_ms * speed;
    let t = ((unscaled - delay) / dur.max(1.)).clamp(0., 1.);
    if unscaled >= delay + dur {
        return content;
    }
    w.request_animation_frame();
    let alpha = EASE_OUT.at((t / 0.65).min(1.));
    let offset = if reduced {
        Point::default()
    } else {
        let dy = crate::widgets::dp(cfg.list_offset * (1. - EASE_OUT.at(t))).to_pixels(w.rem_size());
        point(px(0.), dy)
    };
    project(content, 1., offset, alpha, false)
}

struct Projected {
    content: AnyElement,
    scale: f32,
    offset: Point<Pixels>,
    alpha: f32,
    bottom: bool,
    blur: Pixels,
}

impl IntoElement for Projected {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
impl Element for Projected {
    type RequestLayoutState = ();
    type PrepaintState = PaintTransform;
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.content.request_layout(w, cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) -> PaintTransform {
        let mut pivot = bounds.center();
        if self.bottom {
            pivot.y = bounds.bottom();
        }
        let transform =
            PaintTransform::new(pivot, size(self.scale, self.scale), self.offset, self.alpha);
        w.with_paint_transform(Some(transform), |w| self.content.prepaint(w, cx));
        transform
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        transform: &mut PaintTransform,
        w: &mut Window,
        cx: &mut App,
    ) {
        w.with_paint_transform(Some(*transform), |w| self.content.paint(w, cx));
        if self.blur > px(0.) {
            w.blur_backdrop(bounds, self.blur);
        }
    }
}

#[derive(Default)]
struct DisclosureState {
    height: Rc<Cell<Pixels>>,
    tracked: Scalar,
    initialized_height: bool,
    fraction: Scalar,
    surface: Surface,
    last_replay: u64,
}

#[derive(IntoElement)]
pub struct Disclosure {
    pub id: ElementId,
    pub body: Option<Div>,
}

impl RenderOnce for Disclosure {
    fn render(self, w: &mut Window, _: &mut App) -> impl IntoElement {
        let cfg = config();
        let replay = replay_epoch(MotionKind::Accordion);
        w.with_global_id(self.id, |id, w| {
            w.with_element_state(id, |prior: Option<DisclosureState>, w| {
                let open = self.body.is_some();
                let mut state = prior.unwrap_or_else(|| {
                    let surface = Surface::default();
                    if open {
                        surface.settle((), Effect::Accordion);
                    }
                    DisclosureState {
                        height: Rc::default(),
                        tracked: Scalar::at(0.),
                        initialized_height: false,
                        fraction: Scalar::at(open as u8 as f32),
                        surface,
                        last_replay: replay,
                    }
                });
                if open && state.last_replay != replay {
                    state.last_replay = replay;
                    state.fraction = Scalar::at(0.);
                    state.surface.replay(w);
                } else {
                    state.last_replay = replay;
                }
                let fraction = state.fraction.value(
                    open as u8 as f32,
                    if open {
                        cfg.accordion_duration_ms
                    } else {
                        cfg.accordion_collapse_ms()
                    },
                    EASE_IN_OUT,
                    w,
                );
                let measured = state.height.get();
                let measured_f = f32::from(measured);
                if measured_f > 0.5 {
                    if !state.initialized_height || fraction < 1. {
                        state.tracked = Scalar::at(measured_f);
                        state.initialized_height = true;
                    }
                } else if !open && fraction <= 0. {
                    state.initialized_height = false;
                }
                let height = state.height.clone();
                let mut clip = crate::widgets::col()
                    .relative()
                    .w_full()
                    .flex_shrink_0()
                    .overflow_hidden();
                if fraction < 1. {
                    let base = if state.initialized_height {
                        px(state.tracked.last)
                    } else {
                        measured
                    };
                    clip = clip.h(base * fraction);
                } else if open && state.initialized_height && measured_f > 0.5 {
                    let eased_h =
                        state
                            .tracked
                            .value(measured_f, cfg.accordion_duration_ms, EASE_OUT, w);
                    clip = clip.h(px(eased_h));
                }
                if let Some(content) = self.body {
                    clip = clip
                        .child(state.surface.show(
                            (),
                            Effect::Accordion,
                            content.flex_shrink_0(),
                            w,
                        ))
                        .on_children_prepainted(move |bounds, w, _| {
                            if let Some(child) = bounds.first() {
                                let prev = height.get();
                                let next = child.size.height;
                                height.set(next);
                                if prev > px(0.5) && (next - prev).abs() > px(0.5) {
                                    w.request_animation_frame();
                                }
                            }
                        });
                } else {
                    clip = clip.children(state.surface.hide(w));
                }
                (clip, state)
            })
        })
    }
}

#[derive(IntoElement)]
pub struct RevealX {
    pub id: ElementId,
    pub open: bool,
    pub width_dp: f32,
    pub body: Option<AnyElement>,
}

impl RenderOnce for RevealX {
    fn render(self, w: &mut Window, _: &mut App) -> impl IntoElement {
        let Self {
            id,
            open,
            width_dp,
            body,
        } = self;
        w.with_global_id(id, |gid, w| {
            w.with_element_state(gid, |prior: Option<Scalar>, w| {
                let target = if open { width_dp } else { 0. };
                let mut width = prior.unwrap_or_else(|| Scalar::at(target));
                let cur = width.value(
                    target,
                    if open {
                        DURATION_SM_MS
                    } else {
                        DURATION_SM_EXIT_MS
                    },
                    EASE_OUT,
                    w,
                );
                let alpha = (cur / width_dp.max(1.)).clamp(0., 1.);
                let el = div()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .w(crate::widgets::dp(cur))
                    .opacity(alpha)
                    .children(body);
                (el, width)
            })
        })
    }
}

#[derive(IntoElement)]
pub struct RotatingIcon {
    id: ElementId,
    glyph: &'static str,
    size: f32,
    color: Hsla,
    open: bool,
    turns: f32,
}

pub fn chevron(
    id: impl Into<ElementId>,
    glyph: &'static str,
    size: f32,
    color: Hsla,
    open: bool,
    turns: f32,
) -> RotatingIcon {
    RotatingIcon {
        id: id.into(),
        glyph,
        size,
        color,
        open,
        turns,
    }
}

impl RenderOnce for RotatingIcon {
    fn render(self, w: &mut Window, _: &mut App) -> impl IntoElement {
        let Self {
            id,
            glyph,
            size,
            color,
            open,
            turns,
        } = self;
        w.with_global_id(id, |gid, w| {
            w.with_element_state(gid, |prior: Option<Scalar>, w| {
                let target = if open { 1. } else { 0. };
                let mut angle = prior.unwrap_or_else(|| Scalar::at(target));
                let t = angle.value(
                    target,
                    if open {
                        DURATION_SM_MS
                    } else {
                        DURATION_SM_EXIT_MS
                    },
                    EASE_OUT_STRONG,
                    w,
                );
                let icon = crate::widgets::icon(glyph, size, color)
                    .with_transformation(Transformation::rotate(percentage(t * turns)));
                (icon, angle)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::switching;

    /// Regression: the marketplace detail used to call one `preview_buttons`
    /// surface with two ids (`market-close` and `market-actions`) in the same
    /// render. Every frame retargeted the front layer and restarted the entry
    /// animation from `HIDDEN`, so the close/like/download/install controls
    /// never became visible on any backend.
    #[test]
    fn alternating_ids_on_one_surface_never_settle() {
        let mut front = None;
        for _ in 0..8 {
            for id in [11u64, 22u64] {
                assert!(switching(front, id), "an alternating id must retarget");
                front = Some(id);
            }
        }
    }

    #[test]
    fn one_stable_id_per_surface_settles() {
        let mut front = None;
        assert!(switching(front, 7));
        front = Some(7);
        for _ in 0..8 {
            assert!(!switching(front, 7));
            front = Some(7);
        }
    }
}
