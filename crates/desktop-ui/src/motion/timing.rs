use openless_capsule::motion::Ease;
pub use openless_capsule::motion::{EASE_IN, EASE_IN_OUT, EASE_OUT, EASE_OUT_STRONG};
use std::sync::{
    LazyLock, RwLock,
    atomic::{AtomicU64, Ordering},
};

pub const MENU_SQUASH: f32 = 0.92;
pub const MENU_CROSS_SCALE: f32 = 0.96;
pub const MENU_OFFSET: f32 = 4.0;
pub const MENU_DURATION_MS: f32 = DURATION_SM_MS;
pub const MENU_OPACITY_MS: f32 = 150.0;
pub const MENU_EXIT_MS: f32 = DURATION_SM_EXIT_MS;
pub const MENU_BOUNCE_Y1: f32 = 1.0;

pub const SUBMENU_SQUASH: f32 = 0.94;
pub const SUBMENU_CROSS_SCALE: f32 = 0.98;
pub const SUBMENU_OFFSET: f32 = 4.0;
pub const SUBMENU_BOUNCE_Y1: f32 = 1.0;

pub const PANEL_START_SCALE: f32 = 0.96;
pub const PANEL_DAMPING_RATIO: f32 = 1.0;
pub const PANEL_OFFSET_Y: f32 = 8.0;
pub const PANEL_DURATION_MS: f32 = DURATION_MD_MS;
pub const PANEL_OPACITY_MS: f32 = 180.0;
pub const PANEL_EXIT_MS: f32 = DURATION_MD_EXIT_MS;

pub const PREVIEW_START_SCALE: f32 = 0.92;
pub const PREVIEW_DURATION_MS: f32 = DURATION_MD_MS;
pub const PREVIEW_STIFFNESS: f32 = 600.0;
pub const PREVIEW_DAMPING: f32 = 50.0;
pub const PREVIEW_OPACITY_MS: f32 = 180.0;
pub const PREVIEW_EXIT_MS: f32 = DURATION_MD_EXIT_MS;
pub const PREVIEW_BUTTON_START_SCALE: f32 = 0.94;
pub const PREVIEW_BUTTON_DELAY_MS: f32 = 40.0;
pub const PREVIEW_BUTTON_DURATION_MS: f32 = DURATION_SM_MS;

pub const TOOLBAR_SURFACE_OPACITY_MS: f32 = 150.0;
pub const TOOLBAR_SURFACE_TRANSFORM_MS: f32 = 180.0;
pub const TOOLBAR_LAG_MS: f32 = 30.0;
pub const TOOLBAR_SLIDE_PX: f32 = 10.0;
pub const TOOLBAR_EXIT_MS: f32 = DURATION_SM_EXIT_MS;
pub const TOOLBAR_BUTTON_OPACITY_FROM: f32 = 0.72;

pub const TOOLTIP_DURATION_MS: f32 = 150.0;
pub const TOOLTIP_OPACITY_MS: f32 = 150.0;
pub const TOOLTIP_OFFSET: f32 = 0.0;
pub const TOOLTIP_START_SCALE: f32 = 1.0;
pub const TOOLTIP_EXIT_MS: f32 = 120.0;

pub const ACCORDION_DURATION_MS: f32 = DURATION_MD_MS;
pub const ACCORDION_COLLAPSE_MS: f32 = DURATION_MD_EXIT_MS;
pub const ACCORDION_OFFSET: f32 = 6.0;
pub const ACCORDION_CONTENT_DELAY_MS: f32 = 20.0;

pub const LIST_DURATION_MS: f32 = DURATION_SM_MS;
pub const LIST_OFFSET: f32 = 8.0;
pub const LIST_STAGGER_MS: f32 = 10.0;
pub const LIST_STAGGER_CAP: f32 = 4.0;

pub const TOAST_OFFSET: f32 = 10.0;
pub const TOAST_START_SCALE: f32 = 0.96;
pub const TOAST_DURATION_MS: f32 = DURATION_MD_MS;
pub const TOAST_STIFFNESS: f32 = 600.0;
pub const TOAST_DAMPING: f32 = 50.0;
pub const TOAST_OPACITY_MS: f32 = DURATION_SM_MS;
pub const TOAST_EXIT_MS: f32 = DURATION_SM_EXIT_MS;
pub const TOAST_LINE_OUT_MS: f32 = DURATION_SM_EXIT_MS;
pub const TOAST_LINE_IN_DELAY_MS: f32 = 20.0;
pub const TOAST_LINE_IN_END_MS: f32 = DURATION_MD_MS;
pub const TOAST_ICON_SWAP_MS: f32 = DURATION_SM_MS;

pub const NOTIF_ENTER_MS: f32 = DURATION_LG_MS;
pub const NOTIF_ENTER_OFFSET: f32 = 12.0;
pub const NOTIF_EXPAND_MS: f32 = DURATION_MD_MS;
pub const NOTIF_DISMISS_MS: f32 = DURATION_MD_EXIT_MS;
pub const NOTIF_DISMISS_OFFSET_X: f32 = 16.0;
pub const NOTIF_CLOSE_GAP_MS: f32 = DURATION_SM_MS;

pub const PAGE_DURATION_MS: f32 = DURATION_LG_MS;
pub const PAGE_OPACITY_MS: f32 = DURATION_SM_MS;
pub const PAGE_EXIT_MS: f32 = DURATION_MD_EXIT_MS;
pub const PAGE_OFFSET: f32 = 8.0;
pub const SECTION_DURATION_MS: f32 = DURATION_MD_MS;
pub const SECTION_OPACITY_MS: f32 = 180.0;
pub const SECTION_EXIT_MS: f32 = DURATION_SM_EXIT_MS;
pub const DRAWER_DURATION_MS: f32 = DURATION_MD_MS;
pub const DRAWER_EXIT_MS: f32 = DURATION_MD_EXIT_MS;
pub const DRAWER_CONTENT_DELAY_MS: f32 = 40.0;

pub const BACKDROP_SCALE: f32 = 0.95;
pub const BACKDROP_BLUR_PX: f32 = 4.0;
pub const BACKDROP_DURATION_MS: f32 = DURATION_MD_MS;

#[allow(dead_code)]
pub const DURATION_HOVER_MS: f32 = 120.0;
pub const DURATION_SM_MS: f32 = 180.0;
pub const DURATION_SM_EXIT_MS: f32 = 120.0;
pub const MORPH_WIDTH_MS: f32 = DURATION_MD_MS;
pub const DURATION_MD_MS: f32 = 200.0;
pub const DURATION_MD_EXIT_MS: f32 = 140.0;
pub const DURATION_LG_MS: f32 = 220.0;
#[cfg(not(windows))]
pub const DURATION_LG_EXIT_MS: f32 = 140.0;

pub const SM: f32 = DURATION_SM_MS;
pub const MD: f32 = DURATION_MD_MS;
#[allow(dead_code)]
pub const LG: f32 = DURATION_LG_MS;
pub const REDUCED: f32 = 120.0;

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub stiffness: f32,
    pub damping: f32,
}

#[allow(dead_code)]
impl Spring {
    pub const fn new(stiffness: f32, damping: f32) -> Self {
        Self { stiffness, damping }
    }

    pub fn from_ratio(damping_ratio: f32, duration_ms: f32) -> Self {
        let zeta = damping_ratio.clamp(0.15, 2.0);
        let duration_s = (duration_ms * 0.001).max(0.05);
        let wn = 7.8 / duration_s;
        Self {
            stiffness: wn * wn,
            damping: 2.0 * zeta * wn,
        }
    }

    pub fn eval(self, ms: f32) -> f32 {
        let t = (ms * 0.001).max(0.0);
        if t == 0.0 {
            return 0.0;
        }
        let wn = self.stiffness.max(1.0).sqrt();
        let zeta = self.damping.max(0.1) / (2.0 * wn);
        if zeta < 0.9995 {
            let root = (1.0 - zeta * zeta).sqrt();
            let wd = wn * root;
            let decay = (-zeta * wn * t).exp();
            1.0 - decay * ((wd * t).cos() + (zeta / root) * (wd * t).sin())
        } else if zeta <= 1.0005 {
            1.0 - (-wn * t).exp() * (1.0 + wn * t)
        } else {
            let s = (zeta * zeta - 1.0).sqrt();
            let r1 = -wn * (zeta - s);
            let r2 = -wn * (zeta + s);
            1.0 - (r2 * (r1 * t).exp() - r1 * (r2 * t).exp()) / (r2 - r1)
        }
    }

    pub fn settle_ms(self) -> f32 {
        let wn = self.stiffness.max(1.0).sqrt();
        let zeta = self.damping.max(0.1) / (2.0 * wn);
        let seconds = if zeta < 0.9995 {
            let root = (1.0 - zeta * zeta).sqrt();
            (1.0 / (0.002 * root)).ln() / (zeta * wn)
        } else {
            7.8 / wn
        };
        (seconds * 1000.0).clamp(120.0, 950.0)
    }

    pub fn peak(self) -> (f32, f32) {
        let wn = self.stiffness.max(1.0).sqrt();
        let zeta = self.damping.max(0.1) / (2.0 * wn);
        if zeta >= 0.9995 {
            return (0.0, 0.0);
        }
        let root = (1.0 - zeta * zeta).sqrt();
        let peak_ms = (std::f32::consts::PI / (wn * root)) * 1000.0;
        let overshoot = (-std::f32::consts::PI * zeta / root).exp();
        (overshoot, peak_ms)
    }
}

#[allow(dead_code)]
pub fn bezier_peak(ease: Ease, duration_ms: f32) -> (f32, f32) {
    let mut best_y = 1.0_f32;
    let mut best_t = 0.0_f32;
    for step in 1..=128 {
        let t = step as f32 / 128.0;
        let y = ease.at(t);
        if y > best_y {
            best_y = y;
            best_t = t;
        }
    }
    if best_y > 1.0005 {
        (best_y - 1.0, best_t * duration_ms)
    } else {
        (0.0, 0.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MotionKind {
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

    pub const fn label(self) -> &'static str {
        match self {
            Self::Menu => "Menu",
            Self::Submenu => "Submenu",
            Self::Panel => "Panel",
            Self::Preview => "Preview",
            Self::Toolbar => "Toolbar",
            Self::Tooltip => "Tooltip",
            Self::Accordion => "Accordion",
            Self::List => "List",
            Self::Toast => "Toast",
            Self::Page => "Page",
        }
    }

    pub const fn index(self) -> usize {
        match self {
            Self::Menu => 0,
            Self::Submenu => 1,
            Self::Panel => 2,
            Self::Preview => 3,
            Self::Toolbar => 4,
            Self::Tooltip => 5,
            Self::Accordion => 6,
            Self::List => 7,
            Self::Toast => 8,
            Self::Page => 9,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionConfig {
    pub speed: f32,
    pub slow_mo: bool,
    pub menu_squash: f32,
    pub menu_offset: f32,
    pub menu_bounce_y1: f32,
    pub submenu_squash: f32,
    pub submenu_offset: f32,
    pub submenu_bounce_y1: f32,
    pub panel_start_scale: f32,
    pub panel_damping_ratio: f32,
    pub preview_start_scale: f32,
    pub preview_damping: f32,
    pub toolbar_lag_ms: f32,
    pub toolbar_slide_px: f32,
    pub tooltip_duration_ms: f32,
    pub tooltip_offset: f32,
    pub accordion_duration_ms: f32,
    pub accordion_offset: f32,
    pub accordion_delay_ms: f32,
    pub list_duration_ms: f32,
    pub list_offset: f32,
    pub list_stagger_ms: f32,
    pub toast_damping: f32,
    pub toast_offset: f32,
    pub page_duration_ms: f32,
    pub page_offset: f32,
}

impl Default for MotionConfig {
    fn default() -> Self {
        Self {
            speed: 1.0,
            slow_mo: false,
            menu_squash: MENU_SQUASH,
            menu_offset: MENU_OFFSET,
            menu_bounce_y1: MENU_BOUNCE_Y1,
            submenu_squash: SUBMENU_SQUASH,
            submenu_offset: SUBMENU_OFFSET,
            submenu_bounce_y1: SUBMENU_BOUNCE_Y1,
            panel_start_scale: PANEL_START_SCALE,
            panel_damping_ratio: PANEL_DAMPING_RATIO,
            preview_start_scale: PREVIEW_START_SCALE,
            preview_damping: PREVIEW_DAMPING,
            toolbar_lag_ms: TOOLBAR_LAG_MS,
            toolbar_slide_px: TOOLBAR_SLIDE_PX,
            tooltip_duration_ms: TOOLTIP_DURATION_MS,
            tooltip_offset: TOOLTIP_OFFSET,
            accordion_duration_ms: ACCORDION_DURATION_MS,
            accordion_offset: ACCORDION_OFFSET,
            accordion_delay_ms: ACCORDION_CONTENT_DELAY_MS,
            list_duration_ms: LIST_DURATION_MS,
            list_offset: LIST_OFFSET,
            list_stagger_ms: LIST_STAGGER_MS,
            toast_damping: TOAST_DAMPING,
            toast_offset: TOAST_OFFSET,
            page_duration_ms: PAGE_DURATION_MS,
            page_offset: PAGE_OFFSET,
        }
    }
}

fn approx(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.0005
}

impl MotionConfig {
    pub fn effective_speed(&self) -> f32 {
        (self.speed * if self.slow_mo { 0.25 } else { 1.0 }).clamp(0.125, 4.0)
    }

    pub fn scale_ms(&self, ms: f32) -> f32 {
        (ms / self.effective_speed()).max(1.0)
    }

    #[allow(dead_code)]
    pub fn panel_spring(&self) -> Spring {
        Spring::from_ratio(self.panel_damping_ratio, PANEL_DURATION_MS)
    }

    #[allow(dead_code)]
    pub fn preview_spring(&self) -> Spring {
        Spring::new(PREVIEW_STIFFNESS, self.preview_damping)
    }

    #[allow(dead_code)]
    pub fn toast_spring(&self) -> Spring {
        Spring::new(TOAST_STIFFNESS, self.toast_damping)
    }

    pub fn accordion_collapse_ms(&self) -> f32 {
        (self.accordion_duration_ms * (ACCORDION_COLLAPSE_MS / ACCORDION_DURATION_MS))
            .clamp(90.0, 380.0)
    }

    pub fn kind_dirty(&self, kind: MotionKind) -> bool {
        let d = Self::default();
        if !approx(self.speed, d.speed) {
            return true;
        }
        match kind {
            MotionKind::Menu => {
                !approx(self.menu_squash, d.menu_squash)
                    || !approx(self.menu_offset, d.menu_offset)
                    || !approx(self.menu_bounce_y1, d.menu_bounce_y1)
            }
            MotionKind::Submenu => {
                !approx(self.submenu_squash, d.submenu_squash)
                    || !approx(self.submenu_offset, d.submenu_offset)
                    || !approx(self.submenu_bounce_y1, d.submenu_bounce_y1)
            }
            MotionKind::Panel => {
                !approx(self.panel_start_scale, d.panel_start_scale)
                    || !approx(self.panel_damping_ratio, d.panel_damping_ratio)
            }
            MotionKind::Preview => {
                !approx(self.preview_start_scale, d.preview_start_scale)
                    || !approx(self.preview_damping, d.preview_damping)
            }
            MotionKind::Toolbar => {
                !approx(self.toolbar_lag_ms, d.toolbar_lag_ms)
                    || !approx(self.toolbar_slide_px, d.toolbar_slide_px)
            }
            MotionKind::Tooltip => {
                !approx(self.tooltip_duration_ms, d.tooltip_duration_ms)
                    || !approx(self.tooltip_offset, d.tooltip_offset)
            }
            MotionKind::Accordion => {
                !approx(self.accordion_duration_ms, d.accordion_duration_ms)
                    || !approx(self.accordion_offset, d.accordion_offset)
                    || !approx(self.accordion_delay_ms, d.accordion_delay_ms)
            }
            MotionKind::List => {
                !approx(self.list_duration_ms, d.list_duration_ms)
                    || !approx(self.list_offset, d.list_offset)
                    || !approx(self.list_stagger_ms, d.list_stagger_ms)
            }
            MotionKind::Toast => {
                !approx(self.toast_damping, d.toast_damping)
                    || !approx(self.toast_offset, d.toast_offset)
            }
            MotionKind::Page => {
                !approx(self.page_duration_ms, d.page_duration_ms)
                    || !approx(self.page_offset, d.page_offset)
            }
        }
    }

    pub fn reset_kind(&mut self, kind: MotionKind) {
        let d = Self::default();
        self.speed = d.speed;
        match kind {
            MotionKind::Menu => {
                self.menu_squash = d.menu_squash;
                self.menu_offset = d.menu_offset;
                self.menu_bounce_y1 = d.menu_bounce_y1;
            }
            MotionKind::Submenu => {
                self.submenu_squash = d.submenu_squash;
                self.submenu_offset = d.submenu_offset;
                self.submenu_bounce_y1 = d.submenu_bounce_y1;
            }
            MotionKind::Panel => {
                self.panel_start_scale = d.panel_start_scale;
                self.panel_damping_ratio = d.panel_damping_ratio;
            }
            MotionKind::Preview => {
                self.preview_start_scale = d.preview_start_scale;
                self.preview_damping = d.preview_damping;
            }
            MotionKind::Toolbar => {
                self.toolbar_lag_ms = d.toolbar_lag_ms;
                self.toolbar_slide_px = d.toolbar_slide_px;
            }
            MotionKind::Tooltip => {
                self.tooltip_duration_ms = d.tooltip_duration_ms;
                self.tooltip_offset = d.tooltip_offset;
            }
            MotionKind::Accordion => {
                self.accordion_duration_ms = d.accordion_duration_ms;
                self.accordion_offset = d.accordion_offset;
                self.accordion_delay_ms = d.accordion_delay_ms;
            }
            MotionKind::List => {
                self.list_duration_ms = d.list_duration_ms;
                self.list_offset = d.list_offset;
                self.list_stagger_ms = d.list_stagger_ms;
            }
            MotionKind::Toast => {
                self.toast_damping = d.toast_damping;
                self.toast_offset = d.toast_offset;
            }
            MotionKind::Page => {
                self.page_duration_ms = d.page_duration_ms;
                self.page_offset = d.page_offset;
            }
        }
    }

    pub fn format_tokens(&self) -> String {
        format!(
            "pub const MENU_SQUASH: f32 = {:.2};\n\
             pub const MENU_OFFSET: f32 = {:.1};\n\
             pub const MENU_BOUNCE_Y1: f32 = {:.2};\n\
             pub const SUBMENU_SQUASH: f32 = {:.2};\n\
             pub const SUBMENU_OFFSET: f32 = {:.1};\n\
             pub const SUBMENU_BOUNCE_Y1: f32 = {:.2};\n\
             pub const PANEL_START_SCALE: f32 = {:.2};\n\
             pub const PANEL_DAMPING_RATIO: f32 = {:.2};\n\
             pub const PREVIEW_START_SCALE: f32 = {:.2};\n\
             pub const PREVIEW_DAMPING: f32 = {:.1};\n\
             pub const TOOLBAR_LAG_MS: f32 = {:.0}.0;\n\
             pub const TOOLBAR_SLIDE_PX: f32 = {:.1};\n\
             pub const TOOLTIP_DURATION_MS: f32 = {:.0}.0;\n\
             pub const TOOLTIP_OFFSET: f32 = {:.1};\n\
             pub const ACCORDION_DURATION_MS: f32 = {:.0}.0;\n\
             pub const ACCORDION_OFFSET: f32 = {:.1};\n\
             pub const ACCORDION_CONTENT_DELAY_MS: f32 = {:.0}.0;\n\
             pub const LIST_DURATION_MS: f32 = {:.0}.0;\n\
             pub const LIST_OFFSET: f32 = {:.1};\n\
             pub const LIST_STAGGER_MS: f32 = {:.0}.0;\n\
             pub const TOAST_DAMPING: f32 = {:.1};\n\
             pub const TOAST_OFFSET: f32 = {:.1};\n\
             pub const PAGE_DURATION_MS: f32 = {:.0}.0;\n\
             pub const PAGE_OFFSET: f32 = {:.1};",
            self.menu_squash,
            self.menu_offset,
            self.menu_bounce_y1,
            self.submenu_squash,
            self.submenu_offset,
            self.submenu_bounce_y1,
            self.panel_start_scale,
            self.panel_damping_ratio,
            self.preview_start_scale,
            self.preview_damping,
            self.toolbar_lag_ms,
            self.toolbar_slide_px,
            self.tooltip_duration_ms,
            self.tooltip_offset,
            self.accordion_duration_ms,
            self.accordion_offset,
            self.accordion_delay_ms,
            self.list_duration_ms,
            self.list_offset,
            self.list_stagger_ms,
            self.toast_damping,
            self.toast_offset,
            self.page_duration_ms,
            self.page_offset,
        )
    }
}

static CONFIG: LazyLock<RwLock<MotionConfig>> =
    LazyLock::new(|| RwLock::new(MotionConfig::default()));
static CONFIG_EPOCH: AtomicU64 = AtomicU64::new(1);
static REPLAY: [AtomicU64; 10] = [
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];

thread_local! {
    static LOCAL_CONFIG: std::cell::Cell<(u64, MotionConfig)> =
        std::cell::Cell::new((0, MotionConfig::default()));
}

#[inline]
pub fn config() -> MotionConfig {
    let epoch = CONFIG_EPOCH.load(Ordering::Acquire);
    LOCAL_CONFIG.with(|slot| {
        let (cached_epoch, cached) = slot.get();
        if cached_epoch == epoch {
            return cached;
        }
        let fresh = *CONFIG.read().unwrap_or_else(|e| e.into_inner());
        slot.set((epoch, fresh));
        fresh
    })
}

pub fn update_config(f: impl FnOnce(&mut MotionConfig)) {
    let mut guard = CONFIG.write().unwrap_or_else(|e| e.into_inner());
    f(&mut guard);
    drop(guard);
    CONFIG_EPOCH.fetch_add(1, Ordering::Release);
}

pub fn replay_epoch(kind: MotionKind) -> u64 {
    REPLAY[kind.index()].load(Ordering::Relaxed)
}

pub fn trigger_replay(kind: MotionKind) -> u64 {
    REPLAY[kind.index()].fetch_add(1, Ordering::Relaxed) + 1
}

#[cfg(test)]
mod tests {
    use super::{
        DRAWER_DURATION_MS, DRAWER_EXIT_MS, DURATION_SM_MS, EASE_IN, EASE_IN_OUT, EASE_OUT,
        EASE_OUT_STRONG, Ease, MENU_DURATION_MS, MENU_EXIT_MS, MORPH_WIDTH_MS, MotionConfig,
        MotionKind, NOTIF_CLOSE_GAP_MS, NOTIF_DISMISS_MS, NOTIF_ENTER_MS, NOTIF_EXPAND_MS,
        PAGE_DURATION_MS, PAGE_EXIT_MS, PANEL_DURATION_MS, PANEL_EXIT_MS, PREVIEW_DURATION_MS,
        PREVIEW_EXIT_MS, REDUCED, SECTION_DURATION_MS, SECTION_EXIT_MS, TOAST_DURATION_MS,
        TOAST_EXIT_MS, TOOLTIP_DURATION_MS, TOOLTIP_EXIT_MS, bezier_peak,
    };

    #[test]
    fn canonical_curves_and_durations_follow_role_contracts() {
        let cfg = MotionConfig::default();

        // Entrances use ease-out (no overshoot); exits use ease-in and are shorter than entrances.
        assert_eq!(EASE_OUT, Ease(0.0, 0.0, 0.58, 1.0));
        assert_eq!(EASE_OUT_STRONG, Ease(0.22, 1.0, 0.36, 1.0));
        assert_eq!(EASE_IN, Ease(0.42, 0.0, 1.0, 1.0));
        assert_eq!(EASE_IN_OUT, Ease(0.42, 0.0, 0.58, 1.0));
        for enter in [
            MENU_DURATION_MS,
            PANEL_DURATION_MS,
            PREVIEW_DURATION_MS,
            DRAWER_DURATION_MS,
            TOAST_DURATION_MS,
            NOTIF_ENTER_MS,
            NOTIF_EXPAND_MS,
            NOTIF_CLOSE_GAP_MS,
            TOOLTIP_DURATION_MS,
            PAGE_DURATION_MS,
            SECTION_DURATION_MS,
            MORPH_WIDTH_MS,
        ] {
            assert!((150.0..=220.0).contains(&enter), "{enter}");
        }
        for exit in [
            MENU_EXIT_MS,
            PANEL_EXIT_MS,
            PREVIEW_EXIT_MS,
            DRAWER_EXIT_MS,
            TOAST_EXIT_MS,
            NOTIF_DISMISS_MS,
            TOOLTIP_EXIT_MS,
            PAGE_EXIT_MS,
            SECTION_EXIT_MS,
            REDUCED,
        ] {
            assert!((100.0..=140.0).contains(&exit), "{exit}");
        }
        for curve in [EASE_OUT_STRONG, EASE_IN] {
            assert_eq!(bezier_peak(curve, DURATION_SM_MS).0, 0.);
        }
        for spring in [cfg.panel_spring(), cfg.preview_spring(), cfg.toast_spring()] {
            assert_eq!(spring.peak().0, 0.);
        }

        let mut modified = cfg;
        assert!(!modified.kind_dirty(MotionKind::Menu));
        modified.menu_offset = 12.0;
        assert!(modified.kind_dirty(MotionKind::Menu));
        modified.reset_kind(MotionKind::Menu);
        assert!(!modified.kind_dirty(MotionKind::Menu));
    }
}
