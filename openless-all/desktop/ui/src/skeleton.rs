use crate::widgets::{Palette, col, dp, radius, row};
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
    fill: bool,
}

impl RenderOnce for PulseWrap {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let alpha = pulse_alpha(&self.key, window, cx);
        let mut wrap = div().w_full().opacity(alpha);
        if self.fill {
            wrap = wrap.flex().flex_col().flex_1().h_full().min_h_0();
        }
        wrap.child(self.body)
    }
}

fn bar(p: Palette, width: impl Into<Length>, height: f32) -> Div {
    div()
        .w(width.into())
        .h(dp(height))
        .rounded(dp(height * 0.5))
        .bg(p.line.opacity(if p.dark { 0.85 } else { 0.9 }))
}

/// Compute enough skeleton rows to fill the visible viewport height (with at least
/// `min_rows`, clamped to `max_rows`), preventing blank gaps below the first rows.
pub fn fill_rows(
    available_height_dp: f32,
    row_stride_dp: f32,
    min_rows: usize,
    max_rows: usize,
) -> usize {
    let rows = (available_height_dp.max(0.) / row_stride_dp.max(1.)).ceil() as usize;
    rows.clamp(min_rows, max_rows)
}

/// Parameterized list skeleton matching exact settled row height, gap, and border style.
pub fn list_rows_sized(
    id: impl Into<SharedString>,
    p: Palette,
    count: usize,
    row_height_dp: f32,
    gap_dp: f32,
    bordered: bool,
) -> impl IntoElement {
    let tall = row_height_dp >= 80.;
    let body = col()
        .w_full()
        .gap(dp(gap_dp))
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
                .h(dp(row_height_dp))
                .flex_shrink_0()
                .justify_center()
                .when_else(
                    bordered,
                    |d| {
                        d.rounded(radius::md())
                            .bg(p.bg)
                            .border_1()
                            .border_color(p.line.opacity(0.45))
                            .px(dp(12.))
                    },
                    |d| {
                        d.border_b_1()
                            .border_color(p.line.opacity(0.35))
                            .px(dp(12.))
                    },
                )
                .gap(dp(8.))
                .when(tall, |d| {
                    d.child(bar(p, relative(0.26), 9.).opacity(0.55))
                })
                .child(bar(p, relative(primary_w), 11.))
                .child(bar(p, relative(secondary_w), 9.).opacity(0.65))
        }))
        .into_any_element();
    PulseWrap {
        key: id.into(),
        body,
        fill: false,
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
    let gap = if height_dp <= 60. { 8. } else { 16. };
    card_grid_gapped(id, p, columns, count, height_dp, gap, gap)
}

/// Multi-column card skeleton with independent horizontal and vertical gaps.
pub fn card_grid_gapped(
    id: impl Into<SharedString>,
    p: Palette,
    columns: usize,
    count: usize,
    height_dp: f32,
    gap_x_dp: f32,
    gap_y_dp: f32,
) -> impl IntoElement {
    let cols = columns.max(1) as u16;
    let compact = height_dp <= 60.;
    let body = div()
        .grid()
        .w_full()
        .grid_cols(cols)
        .gap_x(dp(gap_x_dp))
        .gap_y(dp(gap_y_dp))
        .children((0..count).map(|i| {
            let title_w = match i % 4 {
                0 => 0.62,
                1 => 0.48,
                2 => 0.56,
                _ => 0.42,
            };
            let body_w1 = if i % 3 == 0 { 0.88 } else { 0.80 };
            let body_w2 = if i % 2 == 0 { 0.66 } else { 0.54 };
            if compact {
                row()
                    .w_full()
                    .h(dp(height_dp))
                    .flex_shrink_0()
                    .rounded(radius::md())
                    .bg(p.bg)
                    .border_1()
                    .border_color(p.line.opacity(0.45))
                    .px(dp(12.))
                    .gap(dp(8.))
                    .child(bar(p, dp(14.), 14.))
                    .child(bar(p, relative(title_w), 11.))
                    .into_any_element()
            } else {
                col()
                    .w_full()
                    .h(dp(height_dp))
                    .flex_shrink_0()
                    .rounded(radius::card())
                    .bg(p.card)
                    .p(dp(16.))
                    .justify_between()
                    .child(
                        col()
                            .gap(dp(8.))
                            .child(bar(p, relative(title_w), 18.))
                            .child(
                                row()
                                    .gap(dp(8.))
                                    .child(bar(p, dp(18.), 18.).opacity(0.65))
                                    .child(bar(p, relative(0.34), 10.).opacity(0.7)),
                            )
                            .when(height_dp >= 140., |d| {
                                d.child(bar(p, relative(body_w1), 10.).opacity(0.55))
                                    .child(bar(p, relative(body_w2), 10.).opacity(0.5))
                            }),
                    )
                    .when(height_dp >= 140., |d| {
                        d.child(
                            row()
                                .justify_between()
                                .child(bar(p, dp(48.), 12.).opacity(0.6))
                                .child(
                                    row()
                                        .gap(dp(8.))
                                        .child(
                                            bar(p, dp(58.), 33.)
                                                .rounded(radius::inner(radius::CARD, 16.))
                                                .opacity(0.55),
                                        )
                                        .child(
                                            bar(p, dp(88.), 33.)
                                                .rounded(radius::inner(radius::CARD, 16.))
                                                .opacity(0.72),
                                        ),
                                ),
                        )
                    })
                    .into_any_element()
            }
        }))
        .into_any_element();
    PulseWrap {
        key: id.into(),
        body,
        fill: false,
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
        fill: true,
    }
}

/// Shape-matched skeleton for the 365-day activity heatmap matrix.
pub fn heatmap(id: impl Into<SharedString>, p: Palette) -> impl IntoElement {
    let body = col()
        .w_full()
        .h_full()
        .flex_1()
        .min_h(dp(88.))
        .gap(dp(4.))
        .child(
            row()
                .w_full()
                .h(dp(14.5))
                .flex_shrink_0()
                .justify_between()
                .children((0..12).map(|_| bar(p, dp(22.), 8.).opacity(0.5))),
        )
        .child(
            col()
                .w_full()
                .flex_1()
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
                })),
        )
        .into_any_element();
    PulseWrap {
        key: id.into(),
        body,
        fill: true,
    }
}

/// Shape-matched skeleton for settings sections (label + trailing control).
pub fn settings_rows(id: impl Into<SharedString>, p: Palette, count: usize) -> impl IntoElement {
    settings_rows_sized(id, p, count, 42., 12., 4.)
}

/// Parameterized settings skeleton matching settled row height, gap, and vertical padding.
pub fn settings_rows_sized(
    id: impl Into<SharedString>,
    p: Palette,
    count: usize,
    row_height_dp: f32,
    gap_dp: f32,
    pad_y_dp: f32,
) -> impl IntoElement {
    let body = col()
        .w_full()
        .gap(dp(gap_dp))
        .py(dp(pad_y_dp))
        .children((0..count).map(|i| {
            let title_w = if i % 2 == 0 { 0.42 } else { 0.34 };
            row()
                .w_full()
                .h(dp(row_height_dp))
                .flex_shrink_0()
                .justify_between()
                .gap(dp(16.))
                .child(
                    col()
                        .flex_1()
                        .gap(dp(6.))
                        .child(bar(p, relative(title_w), 11.))
                        .when(row_height_dp >= 38., |d| {
                            d.child(bar(p, relative(0.62), 9.).opacity(0.6))
                        }),
                )
                .child(
                    bar(p, dp(72.), (row_height_dp - 10.).clamp(22., 28.))
                        .rounded(radius::md())
                        .opacity(0.75),
                )
        }))
        .into_any_element();
    PulseWrap {
        key: id.into(),
        body,
        fill: false,
    }
}

/// Shape-matched skeleton for text / detail panels (retranscribe, model card, preview).
pub fn detail_lines(id: impl Into<SharedString>, p: Palette) -> impl IntoElement {
    document_lines(id, p, 4)
}

/// Multi-paragraph document / prompt skeleton sized to fill expanded detail surfaces.
pub fn document_lines(id: impl Into<SharedString>, p: Palette, count: usize) -> impl IntoElement {
    let lines = count.max(1);
    let body = col()
        .w_full()
        .gap(dp(12.))
        .py(dp(4.))
        .children((0..lines).map(|i| {
            let is_heading = i == 0 || i % 5 == 0;
            let width = if is_heading {
                if i == 0 { 0.44 } else { 0.36 }
            } else {
                match i % 5 {
                    1 => 0.94,
                    2 => 0.88,
                    3 => 0.91,
                    _ => 0.66,
                }
            };
            let height = if is_heading { 13. } else { 10. };
            let opacity = if is_heading {
                0.88
            } else if i % 5 == 4 {
                0.55
            } else {
                0.68
            };
            div()
                .w_full()
                .flex_shrink_0()
                .when(is_heading && i > 0, |d| d.pt(dp(8.)))
                .child(bar(p, relative(width), height).opacity(opacity))
        }))
        .into_any_element();
    PulseWrap {
        key: id.into(),
        body,
        fill: false,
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

#[cfg(test)]
mod tests {
    use super::fill_rows;

    #[test]
    fn fill_rows_covers_viewport_beyond_first_two_rows() {
        // 800dp window -> ~604dp marketplace viewport -> 3 rows of 220dp stride
        assert_eq!(fill_rows(604., 220., 3, 10), 3);
        // 1080dp window -> ~884dp marketplace viewport -> 5 rows of 220dp stride
        assert_eq!(fill_rows(884., 220., 3, 10), 5);
        // Respects min and max bounds
        assert_eq!(fill_rows(100., 220., 3, 10), 3);
        assert_eq!(fill_rows(5000., 220., 3, 10), 10);
    }
}
