use super::{
    ACCORDION_CONTENT_DELAY_MS, ACCORDION_DURATION_MS, ACCORDION_OFFSET, LIST_DURATION_MS,
    LIST_OFFSET, LIST_STAGGER_MS, MENU_BOUNCE_Y1, MENU_DURATION_MS, MENU_OFFSET, MENU_SQUASH,
    MotionConfig, MotionKind, OUT_CURVE, PAGE_DURATION_MS, PAGE_OFFSET, PANEL_DAMPING_RATIO,
    PANEL_DURATION_MS, PANEL_START_SCALE, PREVIEW_DAMPING, PREVIEW_START_SCALE, SUBMENU_BOUNCE_Y1,
    SUBMENU_OFFSET, SUBMENU_SQUASH, TOAST_DAMPING, TOAST_OFFSET, TOOLBAR_LAG_MS, TOOLBAR_SLIDE_PX,
    TOOLBAR_SURFACE_TRANSFORM_MS, TOOLTIP_DURATION_MS, TOOLTIP_OFFSET, bezier_peak, config,
    trigger_replay, update_config,
};
use crate::{shell::Workspace, widgets::*};
use gpui::{prelude::*, *};
use gpui_component::slider::{Slider, SliderEvent, SliderState};
use openless_capsule::motion::Ease;
use std::collections::HashMap;

pub(crate) struct TuningPanel {
    pub open: bool,
    pub tab: MotionKind,
    sliders: HashMap<&'static str, Entity<SliderState>>,
    pub sample_surface: super::Surface,
    pub sample_seq: u64,
}

impl Default for TuningPanel {
    fn default() -> Self {
        Self {
            open: false,
            tab: MotionKind::Menu,
            sliders: HashMap::new(),
            sample_surface: Default::default(),
            sample_seq: 0,
        }
    }
}

#[derive(Clone, Copy)]
enum Field {
    Speed,
    MenuSquash,
    MenuOffset,
    MenuBounce,
    SubmenuSquash,
    SubmenuOffset,
    SubmenuBounce,
    PanelScale,
    PanelDampingRatio,
    PreviewScale,
    PreviewDamping,
    ToolbarLag,
    ToolbarSlide,
    TooltipDuration,
    TooltipOffset,
    AccordionDuration,
    AccordionOffset,
    AccordionDelay,
    ListDuration,
    ListOffset,
    ListStagger,
    ToastDamping,
    ToastOffset,
    PageDuration,
    PageOffset,
}

struct RowSpec {
    key: &'static str,
    title: &'static str,
    field: Field,
    min: f32,
    max: f32,
    step: f32,
    default: f32,
}

impl Field {
    fn get(self, c: &MotionConfig) -> f32 {
        match self {
            Self::Speed => c.speed,
            Self::MenuSquash => c.menu_squash,
            Self::MenuOffset => c.menu_offset,
            Self::MenuBounce => c.menu_bounce_y1,
            Self::SubmenuSquash => c.submenu_squash,
            Self::SubmenuOffset => c.submenu_offset,
            Self::SubmenuBounce => c.submenu_bounce_y1,
            Self::PanelScale => c.panel_start_scale,
            Self::PanelDampingRatio => c.panel_damping_ratio,
            Self::PreviewScale => c.preview_start_scale,
            Self::PreviewDamping => c.preview_damping,
            Self::ToolbarLag => c.toolbar_lag_ms,
            Self::ToolbarSlide => c.toolbar_slide_px,
            Self::TooltipDuration => c.tooltip_duration_ms,
            Self::TooltipOffset => c.tooltip_offset,
            Self::AccordionDuration => c.accordion_duration_ms,
            Self::AccordionOffset => c.accordion_offset,
            Self::AccordionDelay => c.accordion_delay_ms,
            Self::ListDuration => c.list_duration_ms,
            Self::ListOffset => c.list_offset,
            Self::ListStagger => c.list_stagger_ms,
            Self::ToastDamping => c.toast_damping,
            Self::ToastOffset => c.toast_offset,
            Self::PageDuration => c.page_duration_ms,
            Self::PageOffset => c.page_offset,
        }
    }

    fn set(self, c: &mut MotionConfig, v: f32) {
        match self {
            Self::Speed => c.speed = v,
            Self::MenuSquash => c.menu_squash = v,
            Self::MenuOffset => c.menu_offset = v,
            Self::MenuBounce => c.menu_bounce_y1 = v,
            Self::SubmenuSquash => c.submenu_squash = v,
            Self::SubmenuOffset => c.submenu_offset = v,
            Self::SubmenuBounce => c.submenu_bounce_y1 = v,
            Self::PanelScale => c.panel_start_scale = v,
            Self::PanelDampingRatio => c.panel_damping_ratio = v,
            Self::PreviewScale => c.preview_start_scale = v,
            Self::PreviewDamping => c.preview_damping = v,
            Self::ToolbarLag => c.toolbar_lag_ms = v,
            Self::ToolbarSlide => c.toolbar_slide_px = v,
            Self::TooltipDuration => c.tooltip_duration_ms = v,
            Self::TooltipOffset => c.tooltip_offset = v,
            Self::AccordionDuration => c.accordion_duration_ms = v,
            Self::AccordionOffset => c.accordion_offset = v,
            Self::AccordionDelay => c.accordion_delay_ms = v,
            Self::ListDuration => c.list_duration_ms = v,
            Self::ListOffset => c.list_offset = v,
            Self::ListStagger => c.list_stagger_ms = v,
            Self::ToastDamping => c.toast_damping = v,
            Self::ToastOffset => c.toast_offset = v,
            Self::PageDuration => c.page_duration_ms = v,
            Self::PageOffset => c.page_offset = v,
        }
    }

    fn format(self, v: f32) -> String {
        match self {
            Self::Speed => format!("{v:.2}x"),
            Self::MenuSquash
            | Self::SubmenuSquash
            | Self::PanelScale
            | Self::PanelDampingRatio
            | Self::PreviewScale => format!("{v:.2}"),
            Self::MenuBounce | Self::SubmenuBounce => {
                let (over, _) = bezier_peak(Ease(0.2, v, 0.35, 1.0), MENU_DURATION_MS);
                format!("+{:.1}%", over * 100.0)
            }
            Self::MenuOffset
            | Self::SubmenuOffset
            | Self::ToolbarSlide
            | Self::TooltipOffset
            | Self::AccordionOffset
            | Self::ListOffset
            | Self::ToastOffset
            | Self::PageOffset => format!("{:.0} px", v),
            Self::PreviewDamping | Self::ToastDamping => format!("{:.0}", v),
            Self::ToolbarLag
            | Self::TooltipDuration
            | Self::AccordionDuration
            | Self::AccordionDelay
            | Self::ListDuration
            | Self::ListStagger
            | Self::PageDuration => format!("{:.0} ms", v),
        }
    }
}

fn rows_for(kind: MotionKind) -> Vec<RowSpec> {
    let mut rows = match kind {
        MotionKind::Menu => vec![
            RowSpec {
                key: "m-squash",
                title: "Squash",
                field: Field::MenuSquash,
                min: 0.5,
                max: 1.0,
                step: 0.01,
                default: MENU_SQUASH,
            },
            RowSpec {
                key: "m-offset",
                title: "Offset",
                field: Field::MenuOffset,
                min: 0.0,
                max: 24.0,
                step: 1.0,
                default: MENU_OFFSET,
            },
            RowSpec {
                key: "m-bounce",
                title: "Bounce",
                field: Field::MenuBounce,
                min: 1.0,
                max: 2.2,
                step: 0.01,
                default: MENU_BOUNCE_Y1,
            },
        ],
        MotionKind::Submenu => vec![
            RowSpec {
                key: "sm-squash",
                title: "Squash",
                field: Field::SubmenuSquash,
                min: 0.5,
                max: 1.0,
                step: 0.01,
                default: SUBMENU_SQUASH,
            },
            RowSpec {
                key: "sm-offset",
                title: "Offset",
                field: Field::SubmenuOffset,
                min: 0.0,
                max: 24.0,
                step: 1.0,
                default: SUBMENU_OFFSET,
            },
            RowSpec {
                key: "sm-bounce",
                title: "Bounce",
                field: Field::SubmenuBounce,
                min: 1.0,
                max: 2.2,
                step: 0.01,
                default: SUBMENU_BOUNCE_Y1,
            },
        ],
        MotionKind::Panel => vec![
            RowSpec {
                key: "p-scale",
                title: "Start scale",
                field: Field::PanelScale,
                min: 0.6,
                max: 1.0,
                step: 0.01,
                default: PANEL_START_SCALE,
            },
            RowSpec {
                key: "p-ratio",
                title: "Damping ratio",
                field: Field::PanelDampingRatio,
                min: 0.35,
                max: 1.0,
                step: 0.01,
                default: PANEL_DAMPING_RATIO,
            },
        ],
        MotionKind::Preview => vec![
            RowSpec {
                key: "pv-scale",
                title: "Start scale",
                field: Field::PreviewScale,
                min: 0.5,
                max: 1.0,
                step: 0.01,
                default: PREVIEW_START_SCALE,
            },
            RowSpec {
                key: "pv-damping",
                title: "Damping",
                field: Field::PreviewDamping,
                min: 16.0,
                max: 50.0,
                step: 1.0,
                default: PREVIEW_DAMPING,
            },
        ],
        MotionKind::Toolbar => vec![
            RowSpec {
                key: "tb-lag",
                title: "Lag",
                field: Field::ToolbarLag,
                min: 0.0,
                max: 120.0,
                step: 2.0,
                default: TOOLBAR_LAG_MS,
            },
            RowSpec {
                key: "tb-slide",
                title: "Slide",
                field: Field::ToolbarSlide,
                min: 0.0,
                max: 40.0,
                step: 1.0,
                default: TOOLBAR_SLIDE_PX,
            },
        ],
        MotionKind::Tooltip => vec![
            RowSpec {
                key: "tt-dur",
                title: "Duration",
                field: Field::TooltipDuration,
                min: 60.0,
                max: 320.0,
                step: 5.0,
                default: TOOLTIP_DURATION_MS,
            },
            RowSpec {
                key: "tt-offset",
                title: "Offset",
                field: Field::TooltipOffset,
                min: 0.0,
                max: 16.0,
                step: 1.0,
                default: TOOLTIP_OFFSET,
            },
        ],
        MotionKind::Accordion => vec![
            RowSpec {
                key: "ac-dur",
                title: "Duration",
                field: Field::AccordionDuration,
                min: 120.0,
                max: 500.0,
                step: 10.0,
                default: ACCORDION_DURATION_MS,
            },
            RowSpec {
                key: "ac-offset",
                title: "Offset",
                field: Field::AccordionOffset,
                min: 0.0,
                max: 24.0,
                step: 1.0,
                default: ACCORDION_OFFSET,
            },
            RowSpec {
                key: "ac-delay",
                title: "Delay",
                field: Field::AccordionDelay,
                min: 0.0,
                max: 100.0,
                step: 5.0,
                default: ACCORDION_CONTENT_DELAY_MS,
            },
        ],
        MotionKind::List => vec![
            RowSpec {
                key: "ls-dur",
                title: "Duration",
                field: Field::ListDuration,
                min: 100.0,
                max: 480.0,
                step: 10.0,
                default: LIST_DURATION_MS,
            },
            RowSpec {
                key: "ls-offset",
                title: "Offset",
                field: Field::ListOffset,
                min: 0.0,
                max: 24.0,
                step: 1.0,
                default: LIST_OFFSET,
            },
            RowSpec {
                key: "ls-stagger",
                title: "Stagger",
                field: Field::ListStagger,
                min: 0.0,
                max: 80.0,
                step: 2.0,
                default: LIST_STAGGER_MS,
            },
        ],
        MotionKind::Toast => vec![
            RowSpec {
                key: "ts-damping",
                title: "Damping",
                field: Field::ToastDamping,
                min: 18.0,
                max: 50.0,
                step: 1.0,
                default: TOAST_DAMPING,
            },
            RowSpec {
                key: "ts-offset",
                title: "Offset",
                field: Field::ToastOffset,
                min: 0.0,
                max: 32.0,
                step: 1.0,
                default: TOAST_OFFSET,
            },
        ],
        MotionKind::Page => vec![
            RowSpec {
                key: "pg-dur",
                title: "Duration",
                field: Field::PageDuration,
                min: 100.0,
                max: 480.0,
                step: 10.0,
                default: PAGE_DURATION_MS,
            },
            RowSpec {
                key: "pg-offset",
                title: "Offset",
                field: Field::PageOffset,
                min: 0.0,
                max: 24.0,
                step: 1.0,
                default: PAGE_OFFSET,
            },
        ],
    };
    rows.push(RowSpec {
        key: "speed",
        title: "Speed",
        field: Field::Speed,
        min: 0.5,
        max: 2.0,
        step: 0.05,
        default: 1.0,
    });
    rows
}

fn sample_curve(kind: MotionKind, cfg: &MotionConfig) -> (Vec<f32>, f32, f32, f32) {
    let steps = 64usize;
    match kind {
        MotionKind::Menu => {
            let ease = Ease(0.2, cfg.menu_bounce_y1, 0.35, 1.0);
            let dur = cfg.scale_ms(MENU_DURATION_MS);
            let (over, peak_ms) = bezier_peak(ease, dur);
            let pts = (0..=steps)
                .map(|i| ease.at(i as f32 / steps as f32))
                .collect();
            (pts, over, peak_ms, dur)
        }
        MotionKind::Submenu => {
            let ease = Ease(0.2, cfg.submenu_bounce_y1, 0.35, 1.0);
            let dur = cfg.scale_ms(MENU_DURATION_MS);
            let (over, peak_ms) = bezier_peak(ease, dur);
            let pts = (0..=steps)
                .map(|i| ease.at(i as f32 / steps as f32))
                .collect();
            (pts, over, peak_ms, dur)
        }
        MotionKind::Panel => {
            let spring = cfg.panel_spring();
            let raw_dur = spring.settle_ms().max(PANEL_DURATION_MS);
            let dur = cfg.scale_ms(raw_dur);
            let (over, raw_peak) = spring.peak();
            let pts = (0..=steps)
                .map(|i| spring.eval(raw_dur * i as f32 / steps as f32))
                .collect();
            (pts, over, cfg.scale_ms(raw_peak), dur)
        }
        MotionKind::Preview => {
            let spring = cfg.preview_spring();
            let raw_dur = spring.settle_ms();
            let dur = cfg.scale_ms(raw_dur);
            let (over, raw_peak) = spring.peak();
            let pts = (0..=steps)
                .map(|i| spring.eval(raw_dur * i as f32 / steps as f32))
                .collect();
            (pts, over, cfg.scale_ms(raw_peak), dur)
        }
        MotionKind::Toast => {
            let spring = cfg.toast_spring();
            let raw_dur = spring.settle_ms();
            let dur = cfg.scale_ms(raw_dur);
            let (over, raw_peak) = spring.peak();
            let pts = (0..=steps)
                .map(|i| spring.eval(raw_dur * i as f32 / steps as f32))
                .collect();
            (pts, over, cfg.scale_ms(raw_peak), dur)
        }
        MotionKind::Toolbar => {
            let dur = cfg.scale_ms(TOOLBAR_SURFACE_TRANSFORM_MS + cfg.toolbar_lag_ms);
            let pts = (0..=steps)
                .map(|i| OUT_CURVE.at(i as f32 / steps as f32))
                .collect();
            (pts, 0.0, 0.0, dur)
        }
        MotionKind::Tooltip => {
            let dur = cfg.scale_ms(cfg.tooltip_duration_ms);
            let pts = (0..=steps)
                .map(|i| OUT_CURVE.at(i as f32 / steps as f32))
                .collect();
            (pts, 0.0, 0.0, dur)
        }
        MotionKind::Accordion => {
            let dur = cfg.scale_ms(cfg.accordion_duration_ms);
            let pts = (0..=steps)
                .map(|i| OUT_CURVE.at(i as f32 / steps as f32))
                .collect();
            (pts, 0.0, 0.0, dur)
        }
        MotionKind::List => {
            let dur = cfg.scale_ms(cfg.list_duration_ms);
            let pts = (0..=steps)
                .map(|i| OUT_CURVE.at(i as f32 / steps as f32))
                .collect();
            (pts, 0.0, 0.0, dur)
        }
        MotionKind::Page => {
            let dur = cfg.scale_ms(cfg.page_duration_ms);
            let pts = (0..=steps)
                .map(|i| OUT_CURVE.at(i as f32 / steps as f32))
                .collect();
            (pts, 0.0, 0.0, dur)
        }
    }
}

impl Workspace {
    pub(crate) fn toggle_motion_tuning(&mut self, cx: &mut Context<Self>) {
        self.tuning.open = !self.tuning.open;
        cx.notify();
    }

    pub(crate) fn replay_motion_kind(&mut self, kind: MotionKind, w: &Window, cx: &mut Context<Self>) {
        trigger_replay(kind);
        self.tuning.sample_seq = self.tuning.sample_seq.wrapping_add(1);
        match kind {
            MotionKind::Menu | MotionKind::Submenu | MotionKind::Tooltip => {
                self.tuning.sample_surface.replay(w);
            }
            MotionKind::Panel => {
                self.motion.dialog.panel.replay(w);
                self.tuning.sample_surface.replay(w);
            }
            MotionKind::Preview => {
                self.motion.preview.panel.replay(w);
                self.motion.preview_buttons.replay(w);
                self.tuning.sample_surface.replay(w);
            }
            MotionKind::Toolbar => {
                self.preview_capsule(cx);
                self.tuning.sample_surface.replay(w);
            }
            MotionKind::Accordion => {
                self.tuning.sample_surface.replay(w);
            }
            MotionKind::List => {
                self.changed = std::time::Instant::now();
                self.packs.market.loaded_at = std::time::Instant::now();
            }
            MotionKind::Toast => {
                self.toast(format!("Motion · {} ({:.2}x)", kind.label(), config().effective_speed()), false, cx);
            }
            MotionKind::Page => {
                self.motion.page.replay(w);
                self.motion.drawer.panel.replay(w);
                self.tuning.sample_surface.replay(w);
            }
        }
        cx.notify();
    }

    fn tuning_slider(
        &mut self,
        spec: &RowSpec,
        cfg: &MotionConfig,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.p;
        let current = spec.field.get(cfg);
        let state = if let Some(existing) = self.tuning.sliders.get(spec.key) {
            if (existing.read(cx).value().start() - current).abs() > spec.step * 0.25 {
                existing.update(cx, |s, cx| s.set_value(current, w, cx));
            }
            existing.clone()
        } else {
            let field = spec.field;
            let slider = cx.new(|_| {
                SliderState::new()
                    .min(spec.min)
                    .max(spec.max)
                    .step(spec.step)
                    .default_value(current)
            });
            self.tuning.sliders.insert(spec.key, slider.clone());
            cx.subscribe(&slider, move |s, _, event: &SliderEvent, cx| {
                let SliderEvent::Change(val) = event;
                update_config(|c| field.set(c, val.start()));
                cx.notify();
                let _ = s;
            })
            .detach();
            slider
        };
        let default_frac = ((spec.default - spec.min) / (spec.max - spec.min).max(0.0001)).clamp(0.0, 1.0);
        let tab = self.tuning.tab;
        row()
            .h(dp(30.))
            .gap(dp(10.))
            .flex_shrink_0()
            .child(
                label(spec.title, 12., p.secondary)
                    .w(dp(86.))
                    .flex_shrink_0(),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .h(dp(24.))
                    .flex()
                    .items_center()
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(move |s, _, w, cx| {
                            s.replay_motion_kind(tab, w, cx);
                        }),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(relative(default_frac))
                            .top(dp(5.))
                            .w(px(1.5))
                            .h(dp(14.))
                            .rounded_full()
                            .bg(p.muted.opacity(0.55)),
                    )
                    .child(Slider::new(&state).horizontal()),
            )
            .child(
                row()
                    .min_w(dp(64.))
                    .h(dp(24.))
                    .px(dp(7.))
                    .rounded(dp(7.))
                    .bg(p.surface)
                    .justify_end()
                    .flex_shrink_0()
                    .child(p.numeric(spec.field.format(current), 11.5, p.ink)),
            )
    }

    pub(crate) fn tuning_layer(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.tuning.open {
            return None;
        }
        let p = self.p;
        let cfg = config();
        let tab = self.tuning.tab;
        let dirty = cfg.kind_dirty(tab);

        let speed_seg = p.segments();
        let speed_switch = speed_seg
            .track()
            .child(
                speed_seg
                    .item("speed-1x", "1x", !cfg.slow_mo)
                    .on_press(self.click(cx, |s, w, cx| {
                        update_config(|c| c.slow_mo = false);
                        let tab = s.tuning.tab;
                        s.replay_motion_kind(tab, w, cx);
                    })),
            )
            .child(
                speed_seg
                    .item("speed-025x", "0.25x", cfg.slow_mo)
                    .on_press(self.click(cx, |s, w, cx| {
                        update_config(|c| c.slow_mo = true);
                        let tab = s.tuning.tab;
                        s.replay_motion_kind(tab, w, cx);
                    })),
            );

        let tabs_seg = p.segments();
        let tabs = row()
            .id("motion-tabs")
            .w_full()
            .overflow_x_scroll()
            .flex_shrink_0()
            .child(tabs_seg.track().children(MotionKind::ALL.into_iter().map(|kind| {
                tabs_seg
                    .item(("mtab", kind.index()), kind.label(), tab == kind)
                    .on_press(self.click(cx, move |s, w, cx| {
                        s.tuning.tab = kind;
                        s.replay_motion_kind(kind, w, cx);
                    }))
            })));

        let specs = rows_for(tab);
        let mut slider_rows = col().gap(dp(4.)).flex_shrink_0();
        for spec in &specs {
            slider_rows = slider_rows.child(self.tuning_slider(spec, &cfg, w, cx));
        }

        let (points, overshoot, peak_ms, total_ms) = sample_curve(tab, &cfg);
        let peak_caption: SharedString = if overshoot > 0.001 {
            format!(
                "+{:.1}% @ {:.0} ms · {:.0} ms",
                overshoot * 100.0,
                peak_ms,
                total_ms
            )
            .into()
        } else {
            format!("0% · {:.0} ms", total_ms).into()
        };
        let curve_color = p.blue;
        let baseline_color = p.line_strong();
        let peak_color = p.accent();
        let max_y = points
            .iter()
            .copied()
            .fold(1.15_f32, f32::max)
            .max(1.15);
        let peak_t = if overshoot > 0.001 && total_ms > 0.0 {
            Some(((peak_ms / total_ms).clamp(0.0, 1.0), 1.0 + overshoot))
        } else {
            None
        };
        let chart = div()
            .relative()
            .w_full()
            .h(dp(86.))
            .rounded(dp(12.))
            .bg(p.surface)
            .overflow_hidden()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, w, _| {
                        let pad_x = px(12.);
                        let pad_top = px(18.);
                        let pad_bot = px(10.);
                        let left = bounds.left() + pad_x;
                        let width = (bounds.size.width - pad_x * 2.).max(px(1.));
                        let bottom = bounds.bottom() - pad_bot;
                        let height = (bounds.size.height - pad_top - pad_bot).max(px(1.));
                        let to_pt = |t: f32, y: f32| {
                            let x = left + width * t;
                            let py = bottom - height * (y / max_y).clamp(-0.05, 1.05);
                            point(x, py)
                        };
                        let y1 = to_pt(0., 1.).y;
                        let mut base = PathBuilder::stroke(px(1.));
                        base.move_to(point(left, y1));
                        base.line_to(point(left + width, y1));
                        if let Ok(path) = base.build() {
                            w.paint_path(path, baseline_color);
                        }
                        let mut curve = PathBuilder::stroke(px(2.));
                        for (i, &val) in points.iter().enumerate() {
                            let pt = to_pt(i as f32 / (points.len() - 1).max(1) as f32, val);
                            if i == 0 {
                                curve.move_to(pt);
                            } else {
                                curve.line_to(pt);
                            }
                        }
                        if let Ok(path) = curve.build() {
                            w.paint_path(path, curve_color);
                        }
                        if let Some((pt_t, pt_y)) = peak_t {
                            let center = to_pt(pt_t, pt_y);
                            let r = px(3.5);
                            let dot = Bounds::new(
                                point(center.x - r, center.y - r),
                                size(r * 2., r * 2.),
                            );
                            w.paint_quad(fill(dot, peak_color).corner_radii(r));
                        }
                    },
                )
                .size_full(),
            )
            .child(
                row()
                    .absolute()
                    .top(dp(4.))
                    .right(dp(8.))
                    .child(p.numeric(peak_caption, 11., p.muted)),
            );

        let sample_effect = match tab {
            MotionKind::Menu => super::Effect::Menu(super::MenuOrigin::TopLeft),
            MotionKind::Submenu => super::Effect::Menu(if self.tuning.sample_seq.is_multiple_of(2) {
                super::MenuOrigin::LeftCenter
            } else {
                super::MenuOrigin::RightCenter
            }),
            MotionKind::Panel => super::Effect::Dialog,
            MotionKind::Preview => super::Effect::Preview(0., 0.),
            MotionKind::Toolbar => super::Effect::Badge,
            MotionKind::Tooltip => super::Effect::Tooltip,
            MotionKind::Accordion => super::Effect::Accordion,
            MotionKind::List => super::Effect::Section(1),
            MotionKind::Toast => super::Effect::Notice,
            MotionKind::Page => super::Effect::Section(1),
        };
        let live_chip = self.tuning.sample_surface.show(
            (tab, self.tuning.sample_seq),
            sample_effect,
            row()
                .px(dp(9.))
                .h(dp(24.))
                .rounded(dp(8.))
                .bg(p.subtle)
                .child(label(tab.label(), 11.5, p.blue).font_weight(FontWeight::MEDIUM)),
            w,
        );

        let header = row()
            .justify_between()
            .gap(dp(6.))
            .flex_shrink_0()
            .child(
                row()
                    .gap(dp(8.))
                    .child(label("Motion", 13., p.ink).font_weight(FontWeight::SEMIBOLD))
                    .child(live_chip),
            )
            .child(
                row()
                    .gap(dp(6.))
                    .child(speed_switch)
                    .child(
                        p.button("motion-replay", "Replay")
                            .h(dp(28.))
                            .px(dp(9.))
                            .on_press(self.click(cx, move |s, w, cx| {
                                s.replay_motion_kind(tab, w, cx);
                            })),
                    )
                    .when(dirty, |d| {
                        d.child(
                            p.button("motion-reset", "Reset")
                                .h(dp(28.))
                                .px(dp(9.))
                                .on_press(self.click(cx, move |s, w, cx| {
                                    update_config(|c| c.reset_kind(tab));
                                    s.replay_motion_kind(tab, w, cx);
                                })),
                        )
                    })
                    .child(
                        row()
                            .hover_group("motion-header")
                            .gap(dp(6.))
                            .child(
                                p.tool_in(
                                    "motion-copy",
                                    "copy",
                                    self.t("common.copy"),
                                    "motion-header",
                                    Placement::Bottom,
                                )
                                .size(dp(28.))
                                .on_press(self.click(cx, |s, _, cx| {
                                    s.copy(config().format_tokens(), cx);
                                })),
                            )
                            .child(
                                p.tool_in(
                                    "motion-close",
                                    "x",
                                    self.t("common.close"),
                                    "motion-header",
                                    Placement::Bottom,
                                )
                                .size(dp(28.))
                                .on_press(self.click(cx, |s, _, cx| {
                                    s.tuning.open = false;
                                    cx.notify();
                                })),
                            ),
                    ),
            );

        Some(
            col()
                .id("motion-tuning-panel")
                .occlude()
                .absolute()
                .right(dp(16.))
                .bottom(dp(16.))
                .w(dp(436.))
                .max_w(relative(0.92))
                .p(dp(14.))
                .gap(dp(10.))
                .rounded(dp(20.))
                .bg(p.bg)
                .border_1()
                .border_color(p.line_strong())
                .shadow_lg()
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(header)
                .child(tabs)
                .child(slider_rows)
                .child(chart)
                .into_any_element(),
        )
    }
}
