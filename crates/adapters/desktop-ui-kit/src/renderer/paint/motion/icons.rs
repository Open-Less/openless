use super::*;
use crate::std::f32::consts::PI;
use gpui::{MouseButton, Transformation, point, radians, size};

// Design values in points, degrees and proportional scale. Keep the pointer
// target stationary: only the SVG is transformed around its own center.
struct Gesture {
    duration: f32,
    shift: [f32; 2],
    rotation: f32,
    swell: f32,
}
impl Gesture {
    fn new(glyph: &str) -> Self {
        let (duration, shift, rotation, swell) = match glyph {
            "bell" => (420., [0., -0.6], 14., 0.),
            "settings" => (360., [0., 0.], 36., 0.04),
            "sparkle" | "sparkles" => (340., [0., 0.], 10., 0.14),
            "trash" => (260., [0., -1.2], 9., 0.),
            "pencil" | "feather" => (260., [1.4, -1.4], -7., 0.),
            "chevLeft" | "chevron-left" => (220., [-2., 0.], 0., 0.),
            "chevRight" | "arrowRight" | "send" | "chevron-right" => (220., [2., 0.], 0., 0.),
            "external" | "external-link" | "expand" | "upload" => (220., [1.6, -1.6], 0., 0.),
            "chevDown" | "chevron-down" | "down" | "download" => (220., [0., 1.6], 0., 0.),
            "up" | "arrowUp" => (220., [0., -1.6], 0., 0.),
            "close" | "plus" | "x" => (240., [0., 0.], 45., 0.05),
            "refresh" | "repeat" | "loader" => (360., [0., 0.], 360., 0.),
            "history" | "restore" | "clock" => (300., [0., 0.], -28., 0.),
            "mic" | "overview" | "volume" | "bolt" | "play" => (280., [0., 0.], 0., 0.11),
            "search" | "help" | "info" | "shield" | "lock" | "unlock" | "eye" | "eyeOff"
            | "eye-off" | "filter" | "flask" => (260., [0., 0.], -8., 0.08),
            "check" | "inserted" | "circle-check" | "copy" | "pin" | "unpin" | "vocab"
            | "style" | "translate" | "selectionAsk" | "tag" | "user" | "mail" | "globe" => {
                (220., [0., 0.], 0., 0.1)
            }
            _ => (220., [0., -1.2], 0., 0.05),
        };
        Self {
            duration,
            shift,
            rotation,
            swell,
        }
    }
}
#[derive(Default)]
pub(in crate::renderer::paint) struct Pulses {
    entered: HashMap<Id, Instant>,
    pressed: Option<Id>,
}
impl Pulses {
    pub(super) fn start_frame(&mut self) {
        self.entered
            .retain(|_, time| time.elapsed() < Duration::from_millis(420))
    }
}
impl Motion {
    pub(in crate::renderer::paint) fn transform(
        &self,
        id: Option<Id>,
        glyph: &str,
        s: &Style,
        w: &Window,
    ) -> Transformation {
        let Some(owner) = id.filter(|_| s.animated) else {
            return Transformation::default();
        };
        let icons = self.icons.borrow();
        let pressure = if icons.pressed == Some(owner) {
            0.90
        } else {
            1.
        };
        let Some(at) = icons.entered.get(&owner) else {
            return Transformation::scale(size(pressure, pressure));
        };
        let glyph = glyph
            .rsplit('/')
            .next()
            .unwrap_or(glyph)
            .trim_end_matches(".svg");
        let gesture = Gesture::new(glyph);
        let t = at.elapsed().as_secs_f32() * 1000. / gesture.duration;
        if t >= 1. {
            return Transformation::scale(size(pressure, pressure));
        }
        w.request_animation_frame();
        let wave = (PI * t).sin();
        let zoom = pressure * (1. + wave * gesture.swell);
        let phase = match glyph {
            "bell" => (PI * 3. * t).sin() * (1. - t).powf(1.5),
            "sparkle" | "sparkles" | "trash" => (PI * 2. * t).sin() * (1. - t),
            "refresh" | "repeat" | "loader" => 1. - (1. - t).powi(4),
            _ => wave,
        };
        Transformation::scale(size(zoom, zoom))
            .with_translation(point(
                s.dp(gesture.shift[0] * wave),
                s.dp(gesture.shift[1] * wave),
            ))
            .with_rotation(radians((gesture.rotation * phase).to_radians()))
    }
    pub(in crate::renderer::paint) fn target(
        &self,
        el: Stateful<Div>,
        id: Id,
        notify: bool,
        motion: bool,
        cx: &Context<Surface>,
    ) -> Stateful<Div> {
        el.when(notify || motion, |el| {
            el.on_hover(cx.listener(move |view, hover: &bool, w, cx| {
                if motion {
                    let mut pulses = view.motion.icons.borrow_mut();
                    if *hover {
                        pulses.entered.insert(id, Instant::now());
                    } else if pulses.pressed == Some(id) {
                        pulses.pressed = None;
                    }
                    cx.notify();
                }
                if notify {
                    view.send(Input::Hover(id, *hover), w, cx)
                }
            }))
        })
        .when(motion, |el| {
            el.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, _, _, cx| {
                    view.motion.icons.borrow_mut().pressed = Some(id);
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |view, _, _, cx| {
                    if view.motion.icons.borrow_mut().pressed.take().is_some() {
                        cx.notify();
                    }
                }),
            )
        })
    }
}
