use super::*;
use std::{cell::Cell, rc::Rc};

fn day_at(rect: Bounds<Pixels>, pos: Point<Pixels>, weeks: usize) -> Option<usize> {
    if weeks == 0 || !rect.contains(&pos) || rect.size.width <= px(0.) || rect.size.height <= px(0.)
    {
        return None;
    }
    let column = ((pos.x - rect.left()) / rect.size.width * weeks as f32) as usize;
    let day = ((pos.y - rect.top()) / rect.size.height * 7.) as usize;
    (column < weeks && day < 7).then_some(column * 7 + day)
}

fn cell_bounds(rect: Bounds<Pixels>, index: usize, weeks: usize) -> Bounds<Pixels> {
    let width = rect.size.width / weeks as f32;
    let height = rect.size.height / 7.;
    let side = (width.min(height) * 0.8).max(px(1.));
    let x = width * (index / 7) as f32 + (width - side) * 0.5;
    let y = height * (index % 7) as f32 + (height - side) * 0.5;
    Bounds::new(rect.origin + point(x, y), size(side, side))
}

impl Workspace {
    fn heat_hint(&self, index: usize) -> Option<SharedString> {
        let (date, count) = self.overview.heat.get(index)?;
        let time = date.format(match self.lang.code {
            "zh-CN" | "zh-TW" | "ja" => "%Y年%-m月%-d日",
            "ko" => "%Y년 %-m월 %-d일",
            "fr" | "es" => "%d/%m/%Y",
            "de" => "%d.%m.%Y",
            _ => "%b %-d, %Y",
        });
        Some(
            format!(
                "{} · {}",
                time,
                self.lang.count("overview.activityCount", *count)
            )
            .into(),
        )
    }

    pub(super) fn calendar(&self, w: &Window, cx: &Context<Self>) -> Div {
        let o = &self.overview;
        let p = self.p;
        if o.failed && o.heat.is_empty() {
            return col()
                .flex_1()
                .justify_center()
                .px(dp(18.))
                .child(
                    self.empty_state(
                        "overview-heatmap-failed",
                        EmptySize::Card,
                        EmptyKind::Failed,
                        self.t("emptyStates.failed.overviewHeatmapTitle"),
                    )
                    .icon("circle-alert")
                    .primary(
                        EmptyAction::new(
                            "reload-heat",
                            self.t("emptyStates.tryAgain"),
                            self.click(cx, |s, _, cx| {
                                s.refresh(crate::shell::Refresh::History, cx)
                            }),
                        )
                        .retry(self.loading),
                    ),
                );
        }
        if o.heat.is_empty() {
            return col()
                .flex_1()
                .px(dp(18.))
                .justify_center()
                .child(crate::skeleton::heatmap("overview-heatmap-skel", p));
        }
        let focus = o.focus.as_ref().expect("calendar focus");
        let keyboard = focus.is_focused(w).then_some(o.focused).flatten();
        let selected = o.hovered.or(keyboard);
        let names = match self.lang.code {
            "fr" => [
                "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.",
                "nov.", "déc.",
            ],
            "de" => [
                "Jan", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez",
            ],
            "es" => [
                "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic",
            ],
            _ => [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ],
        };
        let weeks = o.heat.len() / 7;
        let colors = [
            p.line,
            p.blue.opacity(0.3),
            p.blue.opacity(0.52),
            p.blue.opacity(0.76),
            p.blue,
        ];
        let cells = o.heat.clone();
        let peak = o.peak.max(1);
        let caption = row()
            .w_full()
            .children(names.into_iter().enumerate().map(|(i, name)| {
                let text = match self.lang.code {
                    "zh-CN" | "zh-TW" | "ja" => format!("{}月", i + 1),
                    "ko" => format!("{}월", i + 1),
                    _ => name.to_string(),
                };
                label(text, 10., p.muted).flex_1().text_center()
            }));
        let geometry = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let store = geometry.clone();
        let pointer = geometry.clone();
        let key_geo = geometry.clone();
        let active = focus.clone();
        let blur_focus = focus.clone();
        let blur_index = o.focused;
        let board = div()
            .id("calendar")
            .relative()
            .w_full()
            .flex_1()
            .min_h_0()
            .track_focus(focus)
            .on_mouse_move(cx.listener(move |s, event: &MouseMoveEvent, w, cx| {
                let rect = pointer.get();
                let index = day_at(rect, event.position, weeks);
                if s.overview.hovered != index {
                    s.overview.hovered = index;
                    cx.notify();
                }
                if let Some(i) = index
                    && let Some(hint) = s.heat_hint(i)
                {
                    crate::hover::enter_cell(
                        w,
                        cx,
                        "overview-heatmap",
                        format!("heat-{i}"),
                        hint,
                        cell_bounds(rect, i, weeks),
                        Placement::Top,
                        event.position,
                    );
                } else {
                    crate::hover::leave_group_direct(w, cx, "overview-heatmap");
                }
            }))
            .on_hover(cx.listener(|s, over: &bool, w, cx| {
                if !over {
                    if s.overview.hovered.take().is_some() {
                        cx.notify();
                    }
                    crate::hover::leave_group_direct(w, cx, "overview-heatmap");
                }
            }))
            .on_press(cx.listener(move |s, event: &ClickEvent, w, cx| {
                let rect = geometry.get();
                if let Some(index) = day_at(rect, event.position(), weeks) {
                    s.overview.focused = Some(index);
                    w.focus(&active);
                    if let Some(hint) = s.heat_hint(index) {
                        crate::hover::focus_cell(
                            w,
                            cx,
                            "overview-heatmap",
                            format!("heat-{index}"),
                            hint,
                            cell_bounds(rect, index, weeks),
                            Placement::Top,
                        );
                    }
                    cx.notify()
                }
            }))
            .on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                let grid = &mut s.overview;
                if grid.heat.is_empty() {
                    return;
                }
                let current = grid.focused.or(grid.hovered).unwrap_or_else(|| {
                    let today = Local::now().date_naive();
                    grid.heat
                        .iter()
                        .position(|(day, _)| *day == today)
                        .unwrap_or(0)
                });
                let next = match event.keystroke.key.as_str() {
                    "left" => Some(current.saturating_sub(7)),
                    "right" => Some(current + 7),
                    "up" => Some(current.saturating_sub(1)),
                    "down" => Some(current + 1),
                    "home" => Some(0),
                    "end" => Some(grid.heat.len() - 1),
                    "space" | "enter" => Some(current),
                    "escape" => {
                        w.focus(&s.focus);
                        crate::hover::dismiss(w, cx);
                        None
                    }
                    _ => return,
                };
                let clamped = next.map(|v| v.min(grid.heat.len() - 1));
                grid.focused = clamped;
                grid.hovered = None;
                if let Some(index) = clamped
                    && let Some(hint) = s.heat_hint(index)
                {
                    let rect = key_geo.get();
                    if weeks > 0 && rect.size.width > px(0.) && rect.size.height > px(0.) {
                        crate::hover::focus_cell(
                            w,
                            cx,
                            "overview-heatmap",
                            format!("heat-{index}"),
                            hint,
                            cell_bounds(rect, index, weeks),
                            Placement::Top,
                        );
                    }
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .child(
                canvas(
                    move |bounds, w, cx| {
                        store.set(w.visual_bounds(bounds));
                        if !blur_focus.is_focused(w)
                            && let Some(idx) = blur_index
                        {
                            crate::hover::blur_cell(w, cx, &format!("heat-{idx}"));
                        }
                    },
                    move |bounds, _, w, _| {
                        if weeks == 0 {
                            return;
                        }
                        let width = bounds.size.width / weeks as f32;
                        let height = bounds.size.height / 7.;
                        let side = (width.min(height) * 0.8).max(px(1.));
                        for (i, (_, count)) in cells.iter().enumerate() {
                            let level = (*count as u64 * 4).div_ceil(peak as u64) as usize;
                            let x = width * (i / 7) as f32 + (width - side) * 0.5;
                            let y = height * (i % 7) as f32 + (height - side) * 0.5;
                            let origin = bounds.origin + point(x, y);
                            let area = Bounds::new(origin, size(side, side));
                            if selected == Some(i) {
                                let border = px(1.5);
                                let edge = side + border * 2.;
                                w.paint_quad(
                                    fill(
                                        Bounds::new(
                                            origin - point(border, border),
                                            size(edge, edge),
                                        ),
                                        p.ink,
                                    )
                                    .corner_radii(edge * 0.25),
                                );
                                w.paint_quad(fill(area, p.card).corner_radii(side * 0.23))
                            }
                            w.paint_quad(fill(area, colors[level]).corner_radii(side * 0.23));
                        }
                    },
                )
                .size_full(),
            );
        col().flex_1().px(dp(18.)).child(caption).child(board)
    }
}
