use crate::widgets::{Palette, col, dp, row};
use gpui::{prelude::*, *};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

const PULSE_CYCLE_MS: f32 = 1400.0;
const MAX_PULSE_CYCLES: f32 = 3.0;

#[derive(Default)]
struct SkeletonClocks {
    starts: HashMap<(AnyWindowHandle, SharedString), Instant>,
    watched: HashSet<AnyWindowHandle>,
}

impl Global for SkeletonClocks {}

fn pulse_alpha(key: &SharedString, window: &mut Window, cx: &mut App) -> f32 {
    if crate::capsule::reduced_motion() || crate::capsule::transitions_disabled() {
        return 0.72;
    }
    let handle = window.window_handle();
    let now = Instant::now();
    let (started, need_watch) = {
        let clocks = cx.default_global::<SkeletonClocks>();
        let need_watch = clocks.watched.insert(handle);
        let started = *clocks
            .starts
            .entry((handle, key.clone()))
            .or_insert(now);
        (started, need_watch)
    };
    if need_watch {
        cx.on_window_closed(move |cx| {
            if !cx.windows().contains(&handle) && cx.has_global::<SkeletonClocks>() {
                let clocks = cx.global_mut::<SkeletonClocks>();
                clocks.watched.remove(&handle);
                clocks.starts.retain(|(w, _), _| *w != handle);
            }
        })
        .detach();
    }
    let elapsed_ms = now.saturating_duration_since(started).as_secs_f32() * 1000.0;
    let total_ms = PULSE_CYCLE_MS * MAX_PULSE_CYCLES;
    if elapsed_ms >= total_ms {
        return 0.72;
    }
    window.request_animation_frame();
    let phase = (elapsed_ms / PULSE_CYCLE_MS) * std::f32::consts::TAU;
    0.58 + 0.24 * (0.5 - 0.5 * phase.cos())
}

#[derive(IntoElement)]
struct PulseWrap {
    key: SharedString,
    body: AnyElement,
}

impl RenderOnce for PulseWrap {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let alpha = pulse_alpha(&self.key, window, cx);
        div().w_full().opacity(alpha).child(self.body)
    }
}

fn bar(p: Palette, width: impl Into<Length>, height: f32) -> Div {
    div()
        .w(width.into())
        .h(dp(height))
        .rounded(dp(height * 0.5))
        .bg(p.line.opacity(if p.dark { 0.85 } else { 0.9 }))
}

/// Shape-matched skeleton for vertical record / rule / channel lists.
pub fn list_rows(id: impl Into<SharedString>, p: Palette, count: usize) -> impl IntoElement {
    let body = col()
        .w_full()
        .gap(dp(8.))
        .children((0..count).map(|i| {
            let primary_w = match i % 3 {
                0 => 0.62,
                1 => 0.48,
                _ => 0.74,
            };
            let secondary_w = match i % 3 {
                0 => 0.34,
                1 => 0.42,
                _ => 0.28,
            };
            col()
                .w_full()
                .rounded(dp(14.))
                .bg(p.bg)
                .border_1()
                .border_color(p.line.opacity(0.45))
                .p(dp(14.))
                .gap(dp(8.))
                .child(bar(p, relative(primary_w), 11.))
                .child(bar(p, relative(secondary_w), 9.).opacity(0.65))
        }))
        .into_any_element();
    PulseWrap {
        key: id.into(),
        body,
    }
}

/// Shape-matched skeleton for multi-column card grids (marketplace, vocab).
pub fn card_grid(
    id: impl Into<SharedString>,
    p: Palette,
    columns: usize,
    count: usize,
    height_dp: f32,
) -> impl IntoElement {
    let cols = columns.max(1) as u16;
    let compact = height_dp <= 60.;
    let body = div()
        .grid()
        .w_full()
        .grid_cols(cols)
        .gap(dp(if compact { 10. } else { 14. }))
        .children((0..count).map(|i| {
            let title_w = if i % 2 == 0 { 0.58 } else { 0.46 };
            if compact {
                row()
                    .w_full()
                    .h(dp(height_dp))
                    .rounded(dp(12.))
                    .bg(p.bg)
                    .border_1()
                    .border_color(p.line.opacity(0.45))
                    .px(dp(12.))
                    .gap(dp(10.))
                    .child(bar(p, dp(14.), 14.))
                    .child(bar(p, relative(title_w), 11.))
                    .into_any_element()
            } else {
                col()
                    .w_full()
                    .h(dp(height_dp))
                    .rounded(dp(16.))
                    .bg(p.bg)
                    .border_1()
                    .border_color(p.line.opacity(0.45))
                    .p(dp(16.))
                    .justify_between()
                    .child(
                        col()
                            .gap(dp(10.))
                            .child(bar(p, relative(title_w), 13.))
                            .child(bar(p, relative(0.36), 10.).opacity(0.7))
                            .child(bar(p, relative(0.84), 9.).opacity(0.55))
                            .child(bar(p, relative(0.64), 9.).opacity(0.55)),
                    )
                    .child(
                        row()
                            .justify_between()
                            .child(bar(p, dp(52.), 10.).opacity(0.6))
                            .child(bar(p, dp(72.), 26.).rounded(dp(9.)).opacity(0.7)),
                    )
                    .into_any_element()
            }
        }))
        .into_any_element();
    PulseWrap {
        key: id.into(),
        body,
    }
}

/// Shape-matched skeleton for period / daily column charts.
pub fn chart_bars(id: impl Into<SharedString>, p: Palette, count: usize) -> impl IntoElement {
    const HEIGHTS: [f32; 10] = [0.28, 0.55, 0.42, 0.78, 0.36, 0.64, 0.48, 0.86, 0.32, 0.58];
    let dense = count > 10;
    let body = div()
        .flex()
        .flex_1()
        .w_full()
        .h_full()
        .min_h(dp(84.))
        .items_end()
        .gap(dp(if dense { 2. } else { 8. }))
        .children((0..count.max(1)).map(|i| {
            let h = HEIGHTS[i % HEIGHTS.len()];
            div()
                .flex_1()
                .h(relative(h))
                .rounded(dp(if dense { 2. } else { 4. }))
                .bg(p.line.opacity(0.75))
        }))
        .into_any_element();
    PulseWrap {
        key: id.into(),
        body,
    }
}

/// Shape-matched skeleton for the 365-day activity heatmap matrix.
pub fn heatmap(id: impl Into<SharedString>, p: Palette) -> impl IntoElement {
    let body = col()
        .w_full()
        .flex_1()
        .min_h(dp(74.))
        .gap(dp(4.))
        .justify_center()
        .children((0..7).map(|r| {
            row()
                .w_full()
                .gap(dp(4.))
                .children((0..26).map(move |c| {
                    let opacity = if (r + c) % 5 == 0 { 0.85 } else { 0.45 };
                    div()
                        .flex_1()
                        .h(dp(8.))
                        .rounded(dp(2.))
                        .bg(p.line.opacity(opacity))
                }))
        }))
        .into_any_element();
    PulseWrap {
        key: id.into(),
        body,
    }
}

/// Shape-matched skeleton for settings sections (label + trailing control).
pub fn settings_rows(id: impl Into<SharedString>, p: Palette, count: usize) -> impl IntoElement {
    let body = col()
        .w_full()
        .gap(dp(12.))
        .py(dp(4.))
        .children((0..count).map(|i| {
            let title_w = if i % 2 == 0 { 0.42 } else { 0.34 };
            row()
                .w_full()
                .min_h(dp(42.))
                .justify_between()
                .gap(dp(16.))
                .child(
                    col()
                        .flex_1()
                        .gap(dp(7.))
                        .child(bar(p, relative(title_w), 11.))
                        .child(bar(p, relative(0.62), 9.).opacity(0.6)),
                )
                .child(bar(p, dp(72.), 28.).rounded(dp(10.)).opacity(0.75))
        }))
        .into_any_element();
    PulseWrap {
        key: id.into(),
        body,
    }
}

/// Shape-matched skeleton for text / detail panels (retranscribe, model card, preview).
pub fn detail_lines(id: impl Into<SharedString>, p: Palette) -> impl IntoElement {
    let body = col()
        .w_full()
        .gap(dp(10.))
        .py(dp(4.))
        .child(bar(p, relative(0.45), 13.))
        .child(bar(p, relative(0.92), 10.).opacity(0.7))
        .child(bar(p, relative(0.84), 10.).opacity(0.65))
        .child(bar(p, relative(0.68), 10.).opacity(0.55))
        .into_any_element();
    PulseWrap {
        key: id.into(),
        body,
    }
}

#[allow(dead_code)]
pub fn reset_clock(key: &str, window: &Window, cx: &mut App) {
    if cx.has_global::<SkeletonClocks>() {
        let handle = window.window_handle();
        let key: SharedString = key.to_owned().into();
        cx.global_mut::<SkeletonClocks>()
            .starts
            .remove(&(handle, key));
    }
}

#[allow(dead_code)]
const _CYCLE_GUARD: Duration = Duration::from_millis(1400);
