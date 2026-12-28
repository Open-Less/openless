use super::*;
use crate::{
    motion::{EASE_IN_OUT, Effect, MD, MenuOrigin, MotionKind, Scalar, Surface, chevron, replay_epoch},
    widgets::{Palette, col, dp, icon, row as hrow},
};
use gpui::{
    AnyElement, BoxShadow, Bounds, Corner, ElementId, Entity, FocusHandle, FontWeight, Hsla,
    MouseButton, Pixels, ScrollHandle, SharedString, Stateful, Subscription, Window, anchored,
    black, canvas, deferred, div, hsla, point, px, rgb, transparent_black,
};
use gpui_component::input::{Input, InputEvent, InputState};
use std::{cell::Cell, rc::Rc};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

const SEARCH_THRESHOLD: usize = 8;

pub(crate) type SelectCallback = Rc<dyn Fn(usize, &mut Window, &mut App)>;

pub(crate) struct Choice {
    pub title: SharedString,
    pub search_text: Option<String>,
    pub icon: Option<&'static str>,
    pub checked: Option<bool>,
    pub disabled: bool,
    pub divider: bool,
    pub danger: bool,
}

pub(crate) enum MenuTrigger {
    Select {
        label: SharedString,
        leading_icon: Option<&'static str>,
        fill: bool,
        bg: Option<Hsla>,
    },
    Custom(Box<dyn FnOnce(bool) -> Stateful<Div>>),
}

#[derive(gpui::IntoElement)]
pub(crate) struct Menu {
    pub id: ElementId,
    pub name: SharedString,
    pub palette: Palette,
    pub trigger: MenuTrigger,
    pub anchor: Corner,
    pub search_placeholder: SharedString,
    pub empty_label: SharedString,
    pub empty_query_label: SharedString,
    pub choices: Vec<Choice>,
    pub select: SelectCallback,
}

struct State {
    open: bool,
    searchable: bool,
    highlighted: Option<usize>,
    visible: Vec<usize>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    scroll: ScrollHandle,
    search_input: Option<Entity<InputState>>,
    _search_sub: Option<Subscription>,
    surface: Surface,
    previous: Option<FocusHandle>,
    disabled: Vec<bool>,
    select: Option<SelectCallback>,
    width_hash: u64,
    width_target: f32,
    width_motion: Option<Scalar>,
    last_replay: u64,
    folded_choices_hash: u64,
    folded_choices: Vec<(String, Option<String>)>,
    filter_query: String,
    filter_choices_hash: u64,
    locked_layout: Rc<Cell<Option<(bool, Pixels, Pixels)>>>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            open: false,
            searchable: false,
            highlighted: None,
            visible: Vec::new(),
            bounds: Rc::new(Cell::new(Bounds::default())),
            scroll: ScrollHandle::new(),
            search_input: None,
            _search_sub: None,
            surface: Surface::default(),
            previous: None,
            disabled: Vec::new(),
            select: None,
            width_hash: 0,
            width_target: 140.,
            width_motion: None,
            last_replay: 0,
            folded_choices_hash: 0,
            folded_choices: Vec::new(),
            filter_query: String::new(),
            filter_choices_hash: 0,
            locked_layout: Rc::new(Cell::new(None)),
        }
    }
}

fn fold_query(s: &str) -> String {
    s.nfkd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect()
}

fn matches_folded(title_folded: &str, extra_folded: Option<&str>, tokens: &[String]) -> bool {
    if tokens.is_empty() {
        return true;
    }
    tokens.iter().all(|token| {
        title_folded.contains(token.as_str())
            || extra_folded.is_some_and(|text| text.contains(token.as_str()))
    })
}

impl State {
    fn close(&mut self, w: &mut Window, cx: &mut App) {
        self.open = false;
        self.highlighted = None;
        self.locked_layout.set(None);
        if let Some(input) = self.search_input.clone() {
            input.update(cx, |i, cx| {
                if !i.value().is_empty() {
                    i.set_value("", w, cx);
                }
            });
        }
        if let Some(previous) = self.previous.take() {
            w.focus(&previous);
        }
    }

    fn first_enabled(&self) -> Option<usize> {
        self.visible
            .iter()
            .copied()
            .find(|&idx| !self.disabled.get(idx).copied().unwrap_or(true))
    }

    fn last_enabled(&self) -> Option<usize> {
        self.visible
            .iter()
            .rev()
            .copied()
            .find(|&idx| !self.disabled.get(idx).copied().unwrap_or(true))
    }

    fn step(&mut self, delta: isize) {
        let len = self.visible.len();
        if len == 0 {
            self.highlighted = None;
            return;
        }
        let current_pos = self
            .highlighted
            .and_then(|h| self.visible.iter().position(|&idx| idx == h));
        let mut pos = match current_pos {
            Some(pos) => (pos as isize + delta).rem_euclid(len as isize) as usize,
            None if delta >= 0 => 0,
            None => len - 1,
        };
        for _ in 0..len {
            let idx = self.visible[pos];
            if !self.disabled.get(idx).copied().unwrap_or(true) {
                self.highlighted = Some(idx);
                self.scroll.scroll_to_item(pos);
                return;
            }
            pos = (pos as isize + delta).rem_euclid(len as isize) as usize;
        }
        self.highlighted = None;
    }
}

struct Presented(AnyWindowHandle, Entity<State>);
impl Global for Presented {}

pub(crate) fn menu_key(key: &str, w: &mut Window, cx: &mut App) -> bool {
    let Some(state) = cx
        .try_global::<Presented>()
        .filter(|p| p.0 == w.window_handle())
        .map(|p| p.1.clone())
    else {
        return false;
    };
    let (open, searchable) = {
        let s = state.read(cx);
        (s.open, s.searchable)
    };
    if !open {
        return false;
    }
    match key {
        "escape" => {
            state.update(cx, |s, cx| {
                s.close(w, cx);
                cx.notify();
            });
            cx.stop_propagation();
            true
        }
        "down" => {
            state.update(cx, |s, cx| {
                s.step(1);
                cx.notify();
            });
            cx.stop_propagation();
            true
        }
        "up" => {
            state.update(cx, |s, cx| {
                s.step(-1);
                cx.notify();
            });
            cx.stop_propagation();
            true
        }
        "home" if !searchable => {
            state.update(cx, |s, cx| {
                s.highlighted = s.first_enabled();
                if let Some(h) = s.highlighted
                    && let Some(pos) = s.visible.iter().position(|&idx| idx == h)
                {
                    s.scroll.scroll_to_item(pos);
                }
                cx.notify();
            });
            cx.stop_propagation();
            true
        }
        "end" if !searchable => {
            state.update(cx, |s, cx| {
                s.highlighted = s.last_enabled();
                if let Some(h) = s.highlighted
                    && let Some(pos) = s.visible.iter().position(|&idx| idx == h)
                {
                    s.scroll.scroll_to_item(pos);
                }
                cx.notify();
            });
            cx.stop_propagation();
            true
        }
        "enter" => {
            let chosen = state.update(cx, |s, cx| {
                let index = s
                    .highlighted
                    .filter(|idx| {
                        s.visible.contains(idx) && !s.disabled.get(*idx).copied().unwrap_or(true)
                    })
                    .or_else(|| s.first_enabled())?;
                let callback = s.select.clone();
                s.close(w, cx);
                cx.notify();
                callback.map(|cb| (index, cb))
            });
            if let Some((index, callback)) = chosen {
                callback(index, w, cx);
            }
            cx.stop_propagation();
            true
        }
        "space" | " " if !searchable => {
            let chosen = state.update(cx, |s, cx| {
                let index = s.highlighted?;
                if s.disabled.get(index).copied().unwrap_or(true) {
                    return None;
                }
                let callback = s.select.clone();
                s.close(w, cx);
                cx.notify();
                callback.map(|cb| (index, cb))
            });
            if let Some((index, callback)) = chosen {
                callback(index, w, cx);
            }
            cx.stop_propagation();
            true
        }
        _ if searchable => true,
        _ => {
            cx.stop_propagation();
            true
        }
    }
}

fn dismiss_other(current: &Entity<State>, w: &mut Window, cx: &mut App) {
    let other = cx
        .try_global::<Presented>()
        .filter(|p| p.0 == w.window_handle() && p.1 != *current)
        .map(|p| p.1.clone());
    if let Some(other) = other {
        other.update(cx, |s, cx| {
            if s.open {
                s.open = false;
                s.highlighted = None;
                if let Some(input) = s.search_input.clone() {
                    input.update(cx, |i, cx| {
                        if !i.value().is_empty() {
                            i.set_value("", w, cx);
                        }
                    });
                }
                cx.notify();
            }
        });
    }
}

fn open_menu(
    state: &Entity<State>,
    searchable: bool,
    placeholder: SharedString,
    initial_highlight: Option<usize>,
    w: &mut Window,
    cx: &mut App,
) {
    dismiss_other(state, w, cx);
    let prev = w.focused(cx);
    let mut focus_input: Option<Entity<InputState>> = None;
    state.update(cx, |s, cx| {
        s.open = true;
        s.searchable = searchable;
        s.previous = prev;
        s.highlighted = initial_highlight;
        if searchable {
            let input = match s.search_input.clone() {
                Some(existing) => existing,
                None => {
                    let entity = cx.new(|cx| InputState::new(w, cx).placeholder(placeholder));
                    let sub = cx.subscribe(&entity, |s: &mut State, _, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change) {
                            s.highlighted = None;
                            s.scroll.scroll_to_item(0);
                            cx.notify();
                        }
                    });
                    s._search_sub = Some(sub);
                    s.search_input = Some(entity.clone());
                    entity
                }
            };
            focus_input = Some(input);
        }
        if let Some(idx) = initial_highlight {
            s.scroll.scroll_to_item(idx);
        }
        cx.notify();
    });
    if let Some(input) = focus_input {
        input.update(cx, |i, cx| {
            i.set_value("", w, cx);
            i.focus(w, cx);
        });
    }
    cx.set_global(Presented(w.window_handle(), state.clone()));
}

fn menu_shadows(dark: bool) -> Vec<BoxShadow> {
    if dark {
        vec![
            BoxShadow {
                color: black().opacity(0.56),
                offset: point(px(0.), px(14.)),
                blur_radius: px(36.),
                spread_radius: px(-8.),
            },
            BoxShadow {
                color: black().opacity(0.28),
                offset: point(px(0.), px(2.)),
                blur_radius: px(8.),
                spread_radius: px(0.),
            },
        ]
    } else {
        vec![
            BoxShadow {
                color: hsla(220. / 360., 0.25, 0.08, 0.18),
                offset: point(px(0.), px(12.)),
                blur_radius: px(28.),
                spread_radius: px(-8.),
            },
            BoxShadow {
                color: black().opacity(0.06),
                offset: point(px(0.), px(2.)),
                blur_radius: px(6.),
                spread_radius: px(0.),
            },
        ]
    }
}

impl Menu {
    fn build(self, w: &mut Window, cx: &mut App) -> AnyElement {
        let Self {
            id,
            name,
            palette: p,
            trigger,
            anchor,
            search_placeholder,
            empty_label,
            empty_query_label,
            choices,
            select,
        } = self;
        let keyed = |suffix: &'static str| {
            ElementId::NamedChild(Box::new(id.clone()), suffix.into())
        };
        let state = w.use_keyed_state(keyed("state"), cx, |_, _| State::default());
        let shown = state.read(cx).open;
        let trigger_bounds = state.read(cx).bounds.clone();
        let surface = state.read(cx).surface.clone();
        let scroll = state.read(cx).scroll.clone();
        let is_select = choices.iter().any(|item| item.checked.is_some());
        let searchable = choices.len() > SEARCH_THRESHOLD;
        let initial_highlight = choices
            .iter()
            .position(|c| c.checked == Some(true) && !c.disabled)
            .or_else(|| choices.iter().position(|c| !c.disabled));

        let query = if shown && searchable {
            state
                .read(cx)
                .search_input
                .as_ref()
                .map(|i| i.read(cx).value().to_string())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let visible_indices: Vec<usize> = if shown {
            let mut ch_hasher = DefaultHasher::new();
            choices.len().hash(&mut ch_hasher);
            for c in &choices {
                c.title.hash(&mut ch_hasher);
                c.search_text.hash(&mut ch_hasher);
            }
            let choices_hash = ch_hasher.finish();
            let disabled: Vec<bool> = choices.iter().map(|c| c.disabled).collect();
            let select_cb = select.clone();
            state.update(cx, |s, _| {
                s.searchable = searchable;
                s.disabled = disabled;
                s.select = Some(select_cb);
                if s.filter_choices_hash != choices_hash || s.filter_query != query {
                    if query.is_empty() {
                        s.visible = (0..choices.len()).collect();
                    } else {
                        if s.folded_choices_hash != choices_hash {
                            s.folded_choices = choices
                                .iter()
                                .map(|c| {
                                    (
                                        fold_query(c.title.as_ref()),
                                        c.search_text.as_deref().map(fold_query),
                                    )
                                })
                                .collect();
                            s.folded_choices_hash = choices_hash;
                        }
                        let tokens: Vec<String> = fold_query(&query)
                            .split_whitespace()
                            .map(ToOwned::to_owned)
                            .collect();
                        s.visible = s
                            .folded_choices
                            .iter()
                            .enumerate()
                            .filter_map(|(i, (t, e))| {
                                matches_folded(t, e.as_deref(), &tokens).then_some(i)
                            })
                            .collect();
                    }
                    s.filter_choices_hash = choices_hash;
                    s.filter_query = query.clone();
                }
                if s.highlighted
                    .is_none_or(|h| !s.visible.contains(&h) || s.disabled.get(h).copied().unwrap_or(true))
                {
                    s.highlighted = s.first_enabled();
                }
                s.visible.clone()
            })
        } else {
            Vec::new()
        };
        let highlighted = state.read(cx).highlighted;
        let search_entity = state.read(cx).search_input.clone();

        let trigger_fill = matches!(trigger, MenuTrigger::Select { fill: true, .. });
        let trigger_el = match trigger {
            MenuTrigger::Select {
                label,
                leading_icon,
                fill,
                bg,
            } => {
                let trigger_width = (!fill).then(|| {
                    let mut h = DefaultHasher::new();
                    f32::from(w.rem_size()).to_bits().hash(&mut h);
                    p.fonts.ui.hash(&mut h);
                    choices.len().hash(&mut h);
                    let mut label_in_choices = false;
                    for c in &choices {
                        c.title.hash(&mut h);
                        if c.title == label {
                            label_in_choices = true;
                        }
                    }
                    if !label_in_choices {
                        label.hash(&mut h);
                    }
                    let key_hash = h.finish();
                    let need_measure = {
                        let s = state.read(cx);
                        s.width_motion.is_none() || s.width_hash != key_hash
                    };
                    if need_measure {
                        let mut max_w = if label_in_choices {
                            0.0_f32
                        } else {
                            p.text_width(w, label.clone(), 13., FontWeight::MEDIUM)
                        };
                        for c in &choices {
                            max_w = max_w.max(p.text_width(
                                w,
                                c.title.clone(),
                                13.,
                                FontWeight::MEDIUM,
                            ));
                        }
                        let icon_pad = if leading_icon.is_some() { 20. } else { 0. };
                        let target = (max_w + 48. + icon_pad).clamp(140., 240.);
                        state.update(cx, |s, _| {
                            s.width_hash = key_hash;
                            s.width_target = target;
                            if s.width_motion.is_none() {
                                s.width_motion = Some(Scalar::at(target));
                            }
                        });
                    }
                    state.update(cx, |s, _| {
                        let target = s.width_target;
                        s.width_motion
                            .get_or_insert_with(|| Scalar::at(target))
                            .value(target, MD, EASE_IN_OUT, w)
                    })
                });
                let idle_bg = bg.unwrap_or_else(|| {
                    p.ink.opacity(if p.dark { 0.08 } else { 0.06 })
                });
                let hover_bg = if bg.is_some() {
                    p.surface
                } else {
                    p.ink.opacity(if p.dark { 0.12 } else { 0.09 })
                };
                let active_bg = p.pressed_bg();
                hrow()
                    .id(keyed("trigger"))
                    .h(dp(32.))
                    .when_else(
                        fill,
                        |d| d.w_full(),
                        |d| d.w(dp(trigger_width.unwrap_or(140.))),
                    )
                    .max_w_full()
                    .px(dp(12.))
                    .gap(dp(8.))
                    .justify_between()
                    .rounded(crate::widgets::radius::md())
                    .bg(idle_bg)
                    .border_1()
                    .border_color(if shown {
                        p.blue.opacity(0.55)
                    } else if bg.is_some() {
                        p.line
                    } else {
                        transparent_black()
                    })
                    .cursor_pointer()
                    .hover(move |d| d.bg(hover_bg))
                    .active(move |d| d.bg(active_bg))
                    .when_some(leading_icon, |d, name| {
                        d.child(icon(name, 13., if shown { p.ink } else { p.muted }))
                    })
                    .child({
                        use crate::hover::HoverExt as _;
                        p.tabular(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(dp(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.ink)
                                .hover_if_truncated(p, 13., FontWeight::MEDIUM, label.clone())
                                .child(label),
                        )
                    })
                    .child(chevron(
                        keyed("chev"),
                        "chevDown",
                        12.,
                        if shown { p.ink } else { p.muted },
                        shown,
                        0.5,
                    ))
            }
            MenuTrigger::Custom(build) => build(shown),
        };

        let save_bounds = trigger_bounds.clone();
        let toggle_state = state.clone();
        let toggle_placeholder = search_placeholder.clone();
        let trigger_box = trigger_el
            .relative()
            .child(
                canvas(move |bounds, _, _| save_bounds.set(bounds), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .on_click(move |_, w, cx| {
                cx.stop_propagation();
                let opening = !toggle_state.read(cx).open;
                if opening {
                    open_menu(
                        &toggle_state,
                        searchable,
                        toggle_placeholder.clone(),
                        initial_highlight,
                        w,
                        cx,
                    );
                } else {
                    toggle_state.update(cx, |s, cx| {
                        s.close(w, cx);
                        cx.notify();
                    });
                }
            });

        let popup = if shown {
            let bounds = trigger_bounds.get();
            let viewport = w.viewport_size();
            let rem = w.rem_size();
            let gap = dp(6.).to_pixels(rem);
            let margin = dp(10.).to_pixels(rem);
            let search_h = if searchable {
                dp(41.).to_pixels(rem)
            } else {
                px(0.)
            };
            let pad_v = dp(10.).to_pixels(rem);
            let divider_count = visible_indices
                .iter()
                .filter(|&&idx| choices[idx].divider)
                .count();
            let natural_list_h = if visible_indices.is_empty() {
                dp(52.).to_pixels(rem)
            } else {
                dp(visible_indices.len() as f32 * 34. + divider_count as f32 * 7. + 2.)
                    .to_pixels(rem)
            };
            let space_below = (viewport.height - bounds.bottom() - gap - margin).max(px(0.));
            let space_above = (bounds.top() - gap - margin).max(px(0.));
            let viewport_max_w = (viewport.width - margin * 2.).max(dp(160.).to_pixels(rem));
            let min_w = if is_select {
                bounds
                    .size
                    .width
                    .max(dp(176.).to_pixels(rem))
                    .min(viewport_max_w)
            } else {
                dp(164.).to_pixels(rem).min(viewport_max_w)
            };
            let max_w = if trigger_fill {
                min_w
            } else {
                min_w
                    .max(dp(if is_select { 360. } else { 280. }).to_pixels(rem))
                    .min(viewport_max_w)
            };

            let (open_above, max_list_h, scrollable, locked_w) = if searchable {
                let locked_slot = state.read(cx).locked_layout.clone();
                let (open_above, locked_list_h, locked_w) =
                    if let Some(locked) = locked_slot.get() {
                        locked
                    } else {
                        let full_dividers = choices.iter().filter(|c| c.divider).count();
                        let full_natural_h = if choices.is_empty() {
                            dp(52.).to_pixels(rem)
                        } else {
                            dp(choices.len() as f32 * 34. + full_dividers as f32 * 7. + 2.)
                                .to_pixels(rem)
                        };
                        let desired_total =
                            (search_h + full_natural_h + pad_v).min(dp(332.).to_pixels(rem));
                        let open_above =
                            space_below < desired_total && space_above > space_below;
                        let avail_h = if open_above { space_above } else { space_below };
                        let list_cap = (avail_h - search_h - pad_v)
                            .min(dp(276.).to_pixels(rem))
                            .max(dp(112.).to_pixels(rem));
                        let locked_list_h = full_natural_h.min(list_cap);
                        let locked_w = if trigger_fill {
                            min_w
                        } else {
                            let widest_dp = choices.iter().fold(0.0_f32, |acc, c| {
                                let text_w =
                                    p.text_width(w, c.title.clone(), 13., FontWeight::MEDIUM);
                                let icon_w = if c.icon.is_some() { 22. } else { 0. };
                                let check_w = if is_select { 22. } else { 0. };
                                acc.max(text_w + icon_w + check_w + 36.)
                            });
                            dp(widest_dp).to_pixels(rem).clamp(min_w, max_w)
                        };
                        let locked = (open_above, locked_list_h, locked_w);
                        locked_slot.set(Some(locked));
                        locked
                    };
                (open_above, locked_list_h, true, Some(locked_w))
            } else {
                let desired_total =
                    (search_h + natural_list_h + pad_v).min(dp(296.).to_pixels(rem));
                let open_above = space_below < desired_total && space_above > space_below;
                let avail_h = if open_above { space_above } else { space_below };
                let max_list_h = (avail_h - search_h - pad_v)
                    .min(dp(276.).to_pixels(rem))
                    .max(dp(112.).to_pixels(rem));
                let scrollable = natural_list_h > max_list_h;
                (open_above, max_list_h, scrollable, None)
            };

            let prefer_right =
                !trigger_fill && matches!(anchor, Corner::TopRight | Corner::BottomRight);
            let right_aligned = prefer_right && bounds.right() >= locked_w.unwrap_or(min_w) + margin;
            let (popup_anchor, anchor_pos) = match (open_above, right_aligned) {
                (false, true) => (Corner::TopRight, point(bounds.right(), bounds.bottom() + gap)),
                (false, false) => (Corner::TopLeft, point(bounds.left(), bounds.bottom() + gap)),
                (true, true) => (Corner::BottomRight, point(bounds.right(), bounds.top() - gap)),
                (true, false) => (Corner::BottomLeft, point(bounds.left(), bounds.top() - gap)),
            };

            let popover_bg = if p.dark {
                Hsla::from(rgb(0x252529))
            } else {
                Hsla::from(rgb(0xfcfcfd))
            };
            let popover_border = if p.dark {
                hsla(214. / 360., 0.32, 0.91, 0.13)
            } else {
                black().opacity(0.10)
            };
            let hover_bg = p.ink.opacity(if p.dark { 0.08 } else { 0.055 });
            let danger_hover = p.red.opacity(if p.dark { 0.16 } else { 0.10 });

            let mut list = col()
                .id(keyed("list"))
                .w_full()
                .min_h_0()
                .when(scrollable, |d| d.h(max_list_h))
                .max_h(max_list_h)
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .gap(dp(2.));

            if visible_indices.is_empty() {
                let trimmed = query.trim();
                let (kind, msg): (crate::empty::EmptyKind, SharedString) = if !trimmed.is_empty() {
                    (
                        crate::empty::EmptyKind::NoResults,
                        empty_query_label.replace("{{query}}", trimmed).into(),
                    )
                } else {
                    (crate::empty::EmptyKind::FirstUse, empty_label.clone())
                };
                list = list.child(crate::empty::EmptyState::new(
                    format!("menu-empty-{id:?}"),
                    crate::empty::EmptySize::Menu,
                    kind,
                    p,
                    msg,
                ));
            } else {
                for &i in &visible_indices {
                    let choice = &choices[i];
                    if choice.divider && query.trim().is_empty() {
                        list = list.child(
                            div()
                                .w_full()
                                .h(px(1.))
                                .my(dp(3.))
                                .px(dp(6.))
                                .flex_shrink_0()
                                .child(div().size_full().bg(p.line)),
                        );
                    }
                    let is_checked = choice.checked == Some(true);
                    let is_highlighted = highlighted == Some(i) && !choice.disabled;
                    let disabled = choice.disabled;
                    let danger = choice.danger;
                    let title = choice.title.clone();
                    let checked = choice.checked;
                    let item_state = state.clone();
                    let hover_state = state.clone();
                    let select_cb = select.clone();
                    let text_color = if danger {
                        p.red
                    } else if is_checked {
                        p.ink
                    } else {
                        p.text
                    };
                    let item_hover = if danger { danger_hover } else { hover_bg };
                    let item_active = if danger {
                        p.red.opacity(if p.dark { 0.24 } else { 0.16 })
                    } else {
                        p.pressed_bg()
                    };

                    let mut item = hrow()
                        .id(ElementId::NamedChild(
                            Box::new(keyed("item")),
                            i.to_string().into(),
                        ))
                        .w_full()
                        .min_h(dp(32.))
                        .px(dp(12.))
                        .py(dp(8.))
                        .gap(dp(8.))
                        .rounded(crate::widgets::radius::inner(
                            crate::widgets::radius::LG,
                            4.,
                        ))
                        .flex_shrink_0()
                        .when(is_highlighted, |d| d.bg(item_hover))
                        .when_else(
                            disabled,
                            |d| d.opacity(0.45).cursor_default(),
                            |d| {
                                d.cursor_pointer()
                                    .hover(move |s| s.bg(item_hover))
                                    .active(move |s| s.bg(item_active))
                                    .on_hover(move |entered, _, cx| {
                                        if *entered && hover_state.read(cx).highlighted != Some(i) {
                                            hover_state.update(cx, |s, cx| {
                                                s.highlighted = Some(i);
                                                cx.notify();
                                            });
                                        }
                                    })
                                    .on_click(move |_, w, cx| {
                                        cx.stop_propagation();
                                        item_state.update(cx, |s, cx| {
                                            s.close(w, cx);
                                            cx.notify();
                                        });
                                        select_cb(i, w, cx);
                                    })
                            },
                        )
                        .when_some(choice.icon, |d, glyph| {
                            d.child(icon(glyph, 14., if danger { p.red } else { p.secondary }))
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(dp(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(text_color)
                                .child(title.clone()),
                        )
                        .when(is_select, |d| {
                            d.child(
                                hrow()
                                    .w(dp(14.))
                                    .justify_center()
                                    .flex_shrink_0()
                                    .when(is_checked, |d| d.child(icon("check", 13., p.blue))),
                            )
                        });

                    if active() {
                        let acc_state = state.clone();
                        let acc_select = select.clone();
                        item = item.child(marker(move |bounds, s, _, _| {
                            let mut node = Node::new(if checked.is_some() {
                                Role::MenuItemRadio
                            } else {
                                Role::MenuItem
                            });
                            node.set_label(title.as_ref());
                            if let Some(checked) = checked {
                                node.set_toggled(if checked {
                                    accesskit::Toggled::True
                                } else {
                                    accesskit::Toggled::False
                                });
                            }
                            let callback = if disabled {
                                node.set_disabled();
                                None
                            } else {
                                node.add_action(Action::Click);
                                let acc_state = acc_state.clone();
                                let acc_select = acc_select.clone();
                                let handler: Callback = Rc::new(move |_, w, cx| {
                                    acc_state.update(cx, |s, cx| {
                                        s.close(w, cx);
                                        cx.notify();
                                    });
                                    acc_select(i, w, cx);
                                });
                                Some(handler)
                            };
                            s.items.push(Item {
                                id: Some(("menu-item", i).into()),
                                stable_id: false,
                                bounds,
                                node,
                                callback,
                                focused: false,
                            });
                        }));
                    }

                    list = list.child(item);
                }
            }

            let out_state = state.clone();
            let out_bounds = trigger_bounds.clone();
            let mut panel = col()
                .id(keyed("popup"))
                .occlude()
                .when_else(
                    trigger_fill,
                    |d| d.w(min_w),
                    |d| {
                        if let Some(w_px) = locked_w {
                            d.w(w_px)
                        } else {
                            d.min_w(min_w).max_w(max_w)
                        }
                    },
                )
                .p(dp(4.))
                .rounded(crate::widgets::radius::lg())
                .bg(popover_bg)
                .border_1()
                .border_color(popover_border)
                .shadow(menu_shadows(p.dark))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down_out(move |event, w, cx| {
                    if out_bounds.get().contains(&event.position) {
                        return;
                    }
                    out_state.update(cx, |s, cx| {
                        if s.open {
                            s.close(w, cx);
                            cx.notify();
                        }
                    });
                });

            if searchable && let Some(input_state) = search_entity {
                panel = panel.child(
                    div()
                        .w_full()
                        .pb(dp(4.))
                        .mb(dp(4.))
                        .border_b_1()
                        .border_color(p.line.opacity(0.75))
                        .child(
                            Input::new(&input_state)
                                .prefix(icon("search", 13., p.muted))
                                .cleanable(true)
                                .rounded(crate::widgets::radius::inner(
                                    crate::widgets::radius::LG,
                                    4.,
                                ))
                                .text_size(dp(12.5))
                                .h(dp(30.)),
                        ),
                );
            }
            panel = panel.child(list);

            let replay = replay_epoch(MotionKind::Menu);
            if state.read(cx).last_replay != replay {
                state.update(cx, |s, _| s.last_replay = replay);
                surface.replay(w);
            }
            Some(
                deferred(
                    anchored()
                        .anchor(popup_anchor)
                        .position(anchor_pos)
                        .snap_to_window_with_margin(px(8.))
                        .child(surface.show(
                            (),
                            Effect::Menu(MenuOrigin::from_corner(popup_anchor)),
                            panel,
                            w,
                        )),
                )
                .with_priority(3),
            )
        } else {
            surface
                .hide(w)
                .map(|el| deferred(el).with_priority(3))
        };

        let container = div()
            .flex()
            .flex_col()
            .min_w_0()
            .when(trigger_fill, |d| d.w_full())
            .child(trigger_box)
            .children(popup);

        if !active() {
            return container.into_any_element();
        }
        let acc_state = state.clone();
        let acc_placeholder = search_placeholder;
        container
            .child(marker(move |bounds, s, _, _| {
                let mut node = Node::new(Role::Button);
                node.set_label(name.as_ref());
                node.set_expanded(shown);
                node.add_action(Action::Click);
                node.add_action(if shown {
                    Action::Collapse
                } else {
                    Action::Expand
                });
                let acc_state = acc_state.clone();
                let acc_placeholder = acc_placeholder.clone();
                let callback: Callback = Rc::new(move |_, w, cx| {
                    let opening = !acc_state.read(cx).open;
                    if opening {
                        open_menu(
                            &acc_state,
                            searchable,
                            acc_placeholder.clone(),
                            initial_highlight,
                            w,
                            cx,
                        );
                    } else {
                        acc_state.update(cx, |data, cx| {
                            data.close(w, cx);
                            cx.notify();
                        });
                    }
                });
                s.items.push(Item {
                    id: Some(id),
                    stable_id: false,
                    bounds,
                    node,
                    callback: Some(callback),
                    focused: false,
                });
            }))
            .into_any_element()
    }
}

impl RenderOnce for Menu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.build(window, cx)
    }
}
