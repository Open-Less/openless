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

fn month_captions(code: &str) -> [SharedString; 12] {
    match code {
        "zh-CN" | "zh-TW" | "ja" => [
            "1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月",
        ],
        "ko" => [
            "1월", "2월", "3월", "4월", "5월", "6월", "7월", "8월", "9월", "10월", "11월", "12월",
        ],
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
    }
    .map(SharedString::new_static)
}

fn format_heatmap_date(date: Date, lang_code: &str) -> String {
    date.strftime(match lang_code {
        "zh-CN" | "zh-TW" | "ja" => "%Y年%-m月%-d日",
        "ko" => "%Y년 %-m월 %-d일",
        "fr" | "es" => "%d/%m/%Y",
        "de" => "%d.%m.%Y",
        _ => "%b %-d, %Y",
    })
    .to_string()
}

/// Isolated GPUI entity for the 53x7 annual activity heatmap canvas.
/// Hovering cells notifies only this entity (and `HoverOverlay`) without rebuilding
/// the cached `SidebarView` or `OverviewUpperView`.
pub(crate) struct CalendarHeatmap {
    heat: Arc<Vec<(Date, u32)>>,
    peak: u32,
    lang: Language,
    p: Palette,
    pub(crate) hovered: Option<usize>,
    focused: Option<usize>,
    focus: FocusHandle,
    workspace_focus: FocusHandle,
    geometry: Rc<Cell<Bounds<Pixels>>>,
    months: [SharedString; 12],
    last_hint: Option<(usize, SharedString, SharedString)>,
}

impl CalendarHeatmap {
    pub(crate) fn new(
        heat: Arc<Vec<(Date, u32)>>,
        peak: u32,
        lang: Language,
        p: Palette,
        workspace_focus: FocusHandle,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            heat,
            peak,
            lang,
            p,
            hovered: None,
            focused: None,
            focus: cx.focus_handle().tab_stop(true),
            workspace_focus,
            geometry: Rc::new(Cell::new(Bounds::default())),
            months: month_captions(lang.code),
            last_hint: None,
        }
    }

    pub(crate) fn sync(
        &mut self,
        heat: &Arc<Vec<(Date, u32)>>,
        peak: u32,
        lang: Language,
        p: Palette,
        reset_selection: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let heat_changed = !Arc::ptr_eq(&self.heat, heat);
        let lang_changed = self.lang.code != lang.code;
        let theme_changed = self.p.dark != p.dark || self.p.fonts.ui != p.fonts.ui;
        if !heat_changed && self.peak == peak && !lang_changed && !theme_changed {
            return false;
        }
        if heat_changed {
            self.heat = heat.clone();
            self.last_hint = None;
            if reset_selection {
                self.hovered = None;
                self.focused = None;
            }
        }
        self.peak = peak;
        if lang_changed {
            self.lang = lang;
            self.months = month_captions(lang.code);
            self.last_hint = None;
        }
        self.p = p;
        cx.notify();
        true
    }

    fn hint_for(&mut self, index: usize) -> Option<(SharedString, SharedString)> {
        if let Some((cached_idx, ref id, ref text)) = self.last_hint
            && cached_idx == index
        {
            return Some((id.clone(), text.clone()));
        }
        let (date, count) = self.heat.get(index)?;
        let time = format_heatmap_date(*date, self.lang.code);
        let id: SharedString = format!("heat-{index}").into();
        let text: SharedString = format!(
            "{} · {}",
            time,
            self.lang.count("overview.activityCount", *count)
        )
        .into();
        self.last_hint = Some((index, id.clone(), text.clone()));
        Some((id, text))
    }
}

impl Render for CalendarHeatmap {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        let weeks = self.heat.len() / 7;
        let keyboard = self.focus.is_focused(w).then_some(self.focused).flatten();
        let selected = self.hovered.or(keyboard);
        let colors = [
            if p.dark {
                gpui::rgb(0x313136).into()
            } else {
                p.line
            },
            p.blue.opacity(0.3),
            p.blue.opacity(0.52),
            p.blue.opacity(0.76),
            p.blue,
        ];
        let cells = self.heat.clone();
        let peak = self.peak.max(1);
        let caption = row().w_full().children(
            self.months
                .iter()
                .map(|text| p.numeric(text.clone(), 10., p.muted).flex_1().text_center()),
        );
        let store = self.geometry.clone();
        let pointer = self.geometry.clone();
        let click_geo = self.geometry.clone();
        let key_geo = self.geometry.clone();
        let active = self.focus.clone();
        let blur_focus = self.focus.clone();
        let blur_index = self.focused;
        let board = div()
            .id("calendar")
            .relative()
            .w_full()
            .flex_1()
            .min_h_0()
            .track_focus(&self.focus)
            .on_mouse_move(cx.listener(move |s, event: &MouseMoveEvent, w, cx| {
                let rect = pointer.get();
                let index = day_at(rect, event.position, weeks);
                if s.hovered != index {
                    s.hovered = index;
                    cx.notify();
                }
                if let Some(i) = index
                    && let Some((id, hint)) = s.hint_for(i)
                {
                    crate::hover::enter_cell(
                        w,
                        cx,
                        crate::hover::CellLabel {
                            group: "overview-heatmap".into(),
                            id,
                            text: hint,
                            anchor: cell_bounds(rect, i, weeks),
                            placement: Placement::Top,
                        },
                        event.position,
                    );
                } else {
                    crate::hover::leave_group_direct(w, cx, "overview-heatmap");
                }
            }))
            .on_hover(cx.listener(|s, over: &bool, w, cx| {
                if !over {
                    if s.hovered.take().is_some() {
                        cx.notify();
                    }
                    crate::hover::leave_group_direct(w, cx, "overview-heatmap");
                }
            }))
            .on_press(cx.listener(move |s, event: &ClickEvent, w, cx| {
                let rect = click_geo.get();
                if let Some(index) = day_at(rect, event.position(), weeks) {
                    s.focused = Some(index);
                    w.focus(&active);
                    if let Some((id, hint)) = s.hint_for(index) {
                        crate::hover::focus_cell(
                            w,
                            cx,
                            "overview-heatmap",
                            id,
                            hint,
                            cell_bounds(rect, index, weeks),
                            Placement::Top,
                        );
                    }
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, cx| {
                if event.keystroke.modifiers.modified() || s.heat.is_empty() {
                    return;
                }
                let current = s.focused.or(s.hovered).unwrap_or_else(|| {
                    let today = ZonedDateTime::now().date();
                    s.heat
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
                    "end" => Some(s.heat.len() - 1),
                    "space" | "enter" => Some(current),
                    "escape" => {
                        w.focus(&s.workspace_focus);
                        crate::hover::dismiss(w, cx);
                        None
                    }
                    _ => return,
                };
                let clamped = next.map(|v| v.min(s.heat.len() - 1));
                s.focused = clamped;
                s.hovered = None;
                if let Some(index) = clamped
                    && let Some((id, hint)) = s.hint_for(index)
                {
                    let rect = key_geo.get();
                    if weeks > 0 && rect.size.width > px(0.) && rect.size.height > px(0.) {
                        crate::hover::focus_cell(
                            w,
                            cx,
                            "overview-heatmap",
                            id,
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
        col().size_full().px(dp(18.)).child(caption).child(board)
    }
}

impl Workspace {
    pub(super) fn calendar(&mut self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.p;
        if self.overview.report.activity_unavailable && self.overview.report.calendar.is_empty() {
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
                )
                .into_any_element();
        }
        if self.overview.report.calendar.is_empty() {
            return col()
                .flex_1()
                .px(dp(18.))
                .justify_center()
                .child(crate::skeleton::heatmap("overview-heatmap-skel", p))
                .into_any_element();
        }
        let heat = self.overview.report.calendar.clone();
        let peak = self.overview.report.peak;
        let lang = self.lang;
        let workspace_focus = self.focus.clone();
        let reset = std::mem::take(&mut self.overview.reset_calendar);
        let view = self
            .overview
            .calendar_view
            .get_or_insert_with(|| {
                cx.new(|cx| CalendarHeatmap::new(heat.clone(), peak, lang, p, workspace_focus, cx))
            })
            .clone();
        if view.update(cx, |c, cx| c.sync(&heat, peak, lang, p, reset, cx))
            || crate::access::is_active()
        {
            w.mark_view_dirty_now(view.entity_id());
        }
        let mut style = StyleRefinement {
            flex_grow: Some(1.),
            flex_shrink: Some(1.),
            ..Default::default()
        };
        style.size.width = Some(relative(1.).into());
        style.min_size.height = Some(px(0.).into());
        AnyView::from(view).cached(style).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Date, format_heatmap_date};

    #[test]
    fn heatmap_date_preserves_multilingual_formats() {
        let date = Date::new(2026, 1, 5).unwrap();
        assert_eq!(format_heatmap_date(date, "zh-CN"), "2026年1月5日");
        assert_eq!(format_heatmap_date(date, "zh-TW"), "2026年1月5日");
        assert_eq!(format_heatmap_date(date, "ja"), "2026年1月5日");
        assert_eq!(format_heatmap_date(date, "ko"), "2026년 1월 5일");
        assert_eq!(format_heatmap_date(date, "fr"), "05/01/2026");
        assert_eq!(format_heatmap_date(date, "es"), "05/01/2026");
        assert_eq!(format_heatmap_date(date, "de"), "05.01.2026");
        assert_eq!(format_heatmap_date(date, "en"), "Jan 5, 2026");
    }
}
