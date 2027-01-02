//! A scene owns its tuning. Frames and exported tokens use the same resolved
//! parameters. No window mutates process-wide animation state.
use crate::std::{collections::BTreeMap, fmt::Write, format, prelude::rust_2024::*};

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub enum MotionKind {
    #[default]
    Menu,
    Submenu,
    Panel,
    Preview,
    Toolbar,
    Tooltip,
    Accordion,
    List,
    Toast,
    Page,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotionCue {
    pub kind: MotionKind,
    pub epoch: u64,
    pub(crate) index: usize,
}
impl MotionCue {
    pub fn new(kind: MotionKind, epoch: u64) -> Self {
        Self {
            kind,
            epoch,
            index: 0,
        }
    }
    pub fn index(mut self, index: usize) -> Self {
        self.index = index;
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MotionProfile {
    pub slow: bool,
    // Only non-default tick values are stored.
    overrides: BTreeMap<&'static str, i32>,
}
pub struct MotionRow {
    pub key: &'static str,
    pub value: i32,
    pub min: i32,
    pub max: i32,
    pub default: i32,
    pub formatted: String,
}

// The public slider deals in integer steps, not lossy rounded float positions.
struct Parameter {
    key: &'static str,
    token: &'static str,
    first: f32,
    step: f32,
    last: i32,
    home: i32,
}
const fn parameter(
    key: &'static str,
    token: &'static str,
    first: f32,
    step: f32,
    last: i32,
    home: i32,
) -> Parameter {
    Parameter {
        key,
        token,
        first,
        step,
        last,
        home,
    }
}
const SPEED: Parameter = parameter("speed", "SPEED", 0.5, 0.05, 30, 10);

impl MotionKind {
    pub const ALL: [Self; 10] = [
        Self::Menu,
        Self::Submenu,
        Self::Panel,
        Self::Preview,
        Self::Toolbar,
        Self::Tooltip,
        Self::Accordion,
        Self::List,
        Self::Toast,
        Self::Page,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Self::Menu => "menu",
            Self::Submenu => "submenu",
            Self::Panel => "panel",
            Self::Preview => "preview",
            Self::Toolbar => "toolbar",
            Self::Tooltip => "tooltip",
            Self::Accordion => "accordion",
            Self::List => "list",
            Self::Toast => "toast",
            Self::Page => "page",
        }
    }

    fn controls(self) -> &'static [Parameter] {
        match self {
            Self::Menu => {
                const {
                    &[
                        parameter("squash", "MENU_SQUASH", 0.5, 0.01, 50, 42),
                        parameter("offset", "MENU_OFFSET", 0., 1., 24, 4),
                        parameter("bounce", "MENU_BOUNCE_Y1", 1., 0.01, 120, 0),
                    ]
                }
            }
            Self::Submenu => {
                const {
                    &[
                        parameter("squash", "SUBMENU_SQUASH", 0.5, 0.01, 50, 44),
                        parameter("offset", "SUBMENU_OFFSET", 0., 1., 24, 4),
                        parameter("bounce", "SUBMENU_BOUNCE_Y1", 1., 0.01, 120, 0),
                    ]
                }
            }
            Self::Panel => {
                const {
                    &[
                        parameter("scale", "PANEL_START_SCALE", 0.6, 0.01, 40, 36),
                        parameter("dampingRatio", "PANEL_DAMPING_RATIO", 0.35, 0.01, 65, 65),
                    ]
                }
            }
            Self::Preview => {
                const {
                    &[
                        parameter("scale", "PREVIEW_START_SCALE", 0.5, 0.01, 50, 42),
                        parameter("damping", "PREVIEW_DAMPING", 16., 1., 34, 34),
                    ]
                }
            }
            Self::Toolbar => {
                const {
                    &[
                        parameter("lag", "TOOLBAR_LAG_MS", 0., 2., 60, 15),
                        parameter("slide", "TOOLBAR_SLIDE_PX", 0., 1., 40, 10),
                    ]
                }
            }
            Self::Tooltip => {
                const {
                    &[
                        parameter("duration", "TOOLTIP_DURATION_MS", 60., 5., 52, 18),
                        parameter("offset", "TOOLTIP_OFFSET", 0., 1., 16, 0),
                    ]
                }
            }
            Self::Accordion => {
                const {
                    &[
                        parameter("duration", "ACCORDION_DURATION_MS", 120., 10., 38, 8),
                        parameter("offset", "ACCORDION_OFFSET", 0., 1., 24, 6),
                        parameter("delay", "ACCORDION_CONTENT_DELAY_MS", 0., 5., 20, 4),
                    ]
                }
            }
            Self::List => {
                const {
                    &[
                        parameter("duration", "LIST_DURATION_MS", 100., 10., 38, 8),
                        parameter("offset", "LIST_OFFSET", 0., 1., 24, 8),
                        parameter("stagger", "LIST_STAGGER_MS", 0., 2., 40, 5),
                    ]
                }
            }
            Self::Toast => {
                const {
                    &[
                        parameter("damping", "TOAST_DAMPING", 18., 1., 32, 32),
                        parameter("offset", "TOAST_OFFSET", 0., 1., 32, 10),
                    ]
                }
            }
            Self::Page => {
                const {
                    &[
                        parameter("duration", "PAGE_DURATION_MS", 100., 10., 38, 12),
                        parameter("offset", "PAGE_OFFSET", 0., 1., 24, 8),
                    ]
                }
            }
        }
    }
    fn fields(self) -> impl Iterator<Item = &'static Parameter> {
        self.controls().iter().chain(crate::std::iter::once(&SPEED))
    }
}

impl Parameter {
    fn tick(&self, profile: &MotionProfile) -> i32 {
        profile
            .overrides
            .get(self.token)
            .copied()
            .unwrap_or(self.home)
    }
    fn value(&self, profile: &MotionProfile) -> f32 {
        self.first + self.step * (self.tick(profile) as f32)
    }
    fn row(&self, profile: &MotionProfile) -> MotionRow {
        let v = self.value(profile);
        let formatted = match self.key {
            "speed" => format!("{v:.2}x"),
            "duration" | "delay" | "stagger" | "lag" => format!("{v:.0} ms"),
            "offset" | "slide" => format!("{v:.0} px"),
            "damping" => format!("{v:.0}"),
            "bounce" => {
                let peak = (0..=64)
                    .map(|i| bezier(i as f32 / 64., v))
                    .fold(1., f32::max);
                format!("+{:.1}%", 100. * (peak - 1.))
            }
            _ => format!("{v:.2}"),
        };
        MotionRow {
            key: self.key,
            min: 0,
            max: self.last,
            default: self.home,
            value: self.tick(profile),
            formatted,
        }
    }
}

impl MotionProfile {
    pub fn rows(&self, kind: MotionKind) -> Vec<MotionRow> {
        kind.fields().map(|field| field.row(self)).collect()
    }
    pub fn adjust(&mut self, kind: MotionKind, key: &str, tick: i32) {
        if let Some(field) = kind.fields().find(|field| field.key == key) {
            let tick = tick.clamp(0, field.last);
            if tick == field.home {
                self.overrides.remove(field.token);
            } else {
                self.overrides.insert(field.token, tick);
            }
        }
    }
    pub fn changed(&self, kind: MotionKind) -> bool {
        kind.fields()
            .any(|field| self.overrides.contains_key(field.token))
    }
    pub fn reset(&mut self, kind: MotionKind) {
        for field in kind.fields() {
            self.overrides.remove(field.token);
        }
    }
    pub fn tokens(&self) -> String {
        let mut text = String::new();
        for field in MotionKind::ALL.into_iter().flat_map(MotionKind::controls) {
            let decimals = if field.step < 1. { 2 } else { 1 };
            let _ = writeln!(
                text,
                "pub const {}: f32 = {:.decimals$};",
                field.token,
                field.value(self)
            );
        }
        text.pop();
        text
    }
    pub fn caption(&self, kind: MotionKind) -> String {
        let curve = self.curve(kind);
        let ms = self.duration(MotionCue::new(kind, 0));
        let (i, peak) = curve
            .into_iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        if peak > 1.001 {
            format!(
                "+{:.1}% @ {:.0} ms · {ms:.0} ms",
                (peak - 1.) * 100.,
                i as f32 / 64. * ms
            )
        } else {
            format!("0% · {ms:.0} ms")
        }
    }
    pub(crate) fn speed(&self) -> f32 {
        SPEED.value(self) * if self.slow { 0.25 } else { 1. }
    }
    pub(crate) fn value(&self, kind: MotionKind, key: &str) -> f32 {
        kind.controls()
            .iter()
            .find(|p| p.key == key)
            .map_or(0., |p| p.value(self))
    }
    fn delay(&self, cue: MotionCue) -> f32 {
        match cue.kind {
            MotionKind::Toolbar => self.value(cue.kind, "lag"),
            MotionKind::Accordion => self.value(cue.kind, "delay"),
            MotionKind::List => self.value(cue.kind, "stagger") * cue.index.min(4) as f32,
            _ => 0.,
        }
    }
    pub(crate) fn duration(&self, cue: MotionCue) -> f32 {
        let active = match cue.kind {
            MotionKind::Menu | MotionKind::Submenu | MotionKind::Toolbar => 180.,
            MotionKind::Panel | MotionKind::Preview | MotionKind::Toast => 200.,
            _ => self.value(cue.kind, "duration"),
        };
        (self.delay(cue) + active) / self.speed()
    }
    pub(crate) fn progress(&self, cue: MotionCue, elapsed_ms: f32) -> f32 {
        let wait = self.delay(cue) / self.speed();
        let t = ((elapsed_ms - wait) / (self.duration(cue) - wait)).clamp(0., 1.);
        if t >= 1. || t <= 0. {
            return t;
        }
        let kind = cue.kind;
        match kind {
            MotionKind::Menu | MotionKind::Submenu => bezier(t, self.value(kind, "bounce")),
            MotionKind::Panel => spring(t, self.value(kind, "dampingRatio")),
            MotionKind::Toast | MotionKind::Preview => spring(t, self.value(kind, "damping") / 50.),
            _ => 1. - (1. - t).powi(4),
        }
    }
    pub(crate) fn curve(&self, kind: MotionKind) -> [f32; 65] {
        let cue = MotionCue::new(kind, 0);
        let ms = self.duration(cue);
        crate::std::array::from_fn(|i| self.progress(cue, ms * (i as f32 / 64.)))
    }
}

fn spring(t: f32, ratio: f32) -> f32 {
    // Unit step of a damped oscillator, normalized to finish on the final frame.
    let response = |time: f32| {
        let a = time * 7.8;
        if ratio >= 0.999 {
            return 1. - (1. + a) * (-a).exp();
        }
        let w = (1. - ratio * ratio).sqrt();
        1. - (-ratio * a).exp() * ((w * a).cos() + ratio * (w * a).sin() / w)
    };
    response(t) / response(1.)
}
fn bezier(x: f32, bounce: f32) -> f32 {
    let cubic = |t: f32, p1: f32, p2: f32| {
        let u = 1. - t;
        3. * u * u * t * p1 + 3. * u * t * t * p2 + t * t * t
    };
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..14 {
        let mid = (lo + hi) / 2.;
        if cubic(mid, 0.2, 0.35) < x {
            lo = mid
        } else {
            hi = mid
        }
    }
    cubic((lo + hi) / 2., bounce, 1.)
}
