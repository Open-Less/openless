use super::*;
use crate::{
    motion::{
        EASE_OUT_STRONG, Effect, MD, MENU_DURATION_MS, MenuOrigin, MotionKind, Scalar, Surface,
        chevron, replay_epoch,
    },
    ui::{OverlayScroll, PopupPlacement, radius, space, type_size},
    widgets::{Palette, col, dp, icon, row as hrow},
};
use gpui::{
    AnyElement, Bounds, Corner, ElementId, Entity, FocusHandle, FontWeight, Hsla, MouseButton,
    Pixels, ScrollHandle, SharedString, Stateful, Subscription, WeakEntity, Window, anchored,
    deferred, div, point, px, size, transparent_black,
};
use gpui_component::input::{Input, InputEvent, InputState};
use std::{cell::Cell, rc::Rc, time::Instant};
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

#[derive(Clone, Copy, PartialEq)]
enum Label {
    Trigger,
    Option(usize),
}

struct State {
    hover: Option<(Label, Instant)>,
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
    option_width: Option<(u64, f32)>,
    popup_width: Option<Scalar>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            hover: None,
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
            option_width: None,
            popup_width: None,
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
    fn hover(&mut self, label: Label, entered: bool) {
        if entered {
            self.hover = Some((label, Instant::now()));
            if let Label::Option(index) = label {
                self.highlighted = Some(index);
            }
        } else if self.hover.is_some_and(|(active, _)| active == label) {
            self.hover = None;
        }
    }

    fn close(&mut self, w: &mut Window, cx: &mut App) {
        self.hover = None;
        self.open = false;
        self.highlighted = None;
        self.select = None;
        self.popup_width = None;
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

struct Presented(AnyWindowHandle, WeakEntity<State>);
impl Global for Presented {}

fn presented(w: &Window, cx: &App) -> Option<Entity<State>> {
    cx.try_global::<Presented>()
        .filter(|p| p.0 == w.window_handle())
        .and_then(|p| p.1.upgrade())
}

pub(crate) fn menu_key(key: &str, w: &mut Window, cx: &mut App) -> bool {
    let Some(state) = presented(w, cx) else {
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
            dismiss_menu(w, cx);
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
        "enter" | "space" | " " if key == "enter" || !searchable => {
            let chosen = state.update(cx, |s, cx| {
                let index = s
                    .highlighted
                    .filter(|idx| {
                        s.visible.contains(idx) && !s.disabled.get(*idx).copied().unwrap_or(true)
                    })
                    .or_else(|| (key == "enter").then(|| s.first_enabled()).flatten())?;
                let callback = s.select.clone();
                s.close(w, cx);
                cx.notify();
                callback.map(|cb| (index, cb))
            });
            if let Some((index, callback)) = chosen {
                // Keyboard events are captured while the owning Workspace is
                // leased. Its selection callback may update that same entity.
                w.defer(cx, move |w, cx| callback(index, w, cx));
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

// Restore the menu owner before a new surface saves its return focus.
pub(crate) fn focus_after_dismissing_menu(w: &mut Window, cx: &mut App) -> Option<FocusHandle> {
    dismiss_menu(w, cx);
    w.focused(cx)
}

pub(crate) fn dismiss_menu(w: &mut Window, cx: &mut App) {
    if let Some(menu) = presented(w, cx).filter(|menu| menu.read(cx).open) {
        menu.update(cx, |s, cx| {
            s.close(w, cx);
            cx.notify();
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
    let prev = focus_after_dismissing_menu(w, cx);
    let mut focus_input: Option<Entity<InputState>> = None;
    state.update(cx, |s, cx| {
        s.open = true;
        s.hover = None;
        s.popup_width = None;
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
                            s.hover = None;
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
        cx.notify();
    });
    if let Some(input) = focus_input {
        input.update(cx, |i, cx| {
            i.set_value("", w, cx);
            i.focus(w, cx);
        });
    }
    cx.set_global(Presented(w.window_handle(), state.downgrade()));
}

fn menu_label(
    p: Palette,
    text: SharedString,
    size: f32,
    color: Hsla,
    hover: Option<(Label, Instant)>,
    label: Label,
) -> Div {
    if crate::capsule::reduced_motion() {
        return p.truncated(text, size, FontWeight::MEDIUM, color).flex_1();
    }
    let base = super::text(div(), &text, false)
        .flex_1()
        .min_w_0()
        .h(dp(size * 1.45))
        .overflow_hidden()
        .text_size(dp(size))
        .line_height(dp(size * 1.45))
        .text_color(color)
        .font_weight(FontWeight::MEDIUM);
    let Some((_, start)) = hover.filter(|(active, _)| *active == label) else {
        return base.truncate().child(text);
    };
    base.child(
        canvas(
            move |_, w, _| {
                let style = w.text_style();
                w.text_system().shape_line(
                    text.clone(),
                    dp(size).to_pixels(w.rem_size()),
                    &[style.to_run(text.len())],
                    None,
                )
            },
            move |bounds, line, w, cx| {
                // Use the capsule's reading speed. Stop requesting frames at the end.
                let overflow = (line.width - bounds.size.width).max(px(0.));
                let offset = px((start.elapsed().as_secs_f32() - 0.55).max(0.) * 34.).min(overflow);
                if offset < overflow {
                    w.request_animation_frame();
                }
                let _ = line.paint(
                    bounds.origin - point(offset, px(0.)),
                    bounds.size.height,
                    w,
                    cx,
                );
            },
        )
        .size_full(),
    )
}

const ROW_HEIGHT: f32 = 32.;
const MAX_LIST_HEIGHT: f32 = 288.;
const MAX_WIDTH: f32 = 340.;
const LABEL_SLACK: f32 = 4.;

// GPUI shapes labels as runs, but its ellipsis pass adds individual glyph
// advances. Let that same pass check our estimate before committing the width.
fn option_label_width(p: Palette, text: &SharedString, w: &Window, cx: &App) -> f32 {
    let rem = w.rem_size();
    let mut style = w.text_style();
    style.font_family = p.fonts.ui.into();
    style.font_weight = FontWeight::MEDIUM;
    let mut wrapper = cx
        .text_system()
        .line_wrapper(style.font(), dp(type_size::CONTROL).to_pixels(rem));
    let mut width = p
        .text_width(w, text.clone(), type_size::CONTROL, FontWeight::MEDIUM)
        .ceil();
    let mut runs = vec![style.to_run(text.len())];
    while width < MAX_WIDTH {
        let measured = wrapper.truncate_line(text.clone(), dp(width).to_pixels(rem), "", &mut runs);
        if measured.len() == text.len() {
            break;
        }
        width += LABEL_SLACK;
    }
    width
}

fn option_width(text: f32, icon: bool, select: bool) -> f32 {
    let slot = 14. + space::ITEM;
    text.ceil()
        + LABEL_SLACK
        + 2. * (space::CONTROL + space::INSET)
        + if icon { slot } else { 0. }
        + if select { slot } else { 0. }
}

fn menu_width(trigger: Pixels, widest: f32, rem: Pixels) -> Pixels {
    // The one-pixel stroke is independent of the user's type scale.
    trigger.max(
        (dp(widest).to_pixels(rem) + px(2.))
            .ceil()
            .min(dp(MAX_WIDTH).to_pixels(rem)),
    )
}

fn rows_height(rows: usize, dividers: usize, rem: Pixels) -> Pixels {
    let items = dp(rows as f32 * ROW_HEIGHT).to_pixels(rem);
    let rule = dp(space::INSET * 2.).to_pixels(rem) + px(1.);
    items + rule * dividers as f32
}

fn list_height(rows: usize, dividers: usize, rem: Pixels) -> Pixels {
    if rows == 0 {
        return dp(52.).to_pixels(rem);
    }
    rows_height(rows, dividers, rem).min(dp(MAX_LIST_HEIGHT).to_pixels(rem))
}

impl Menu {
    pub(crate) const DEFAULT_ANCHOR: Corner = Corner::TopRight;

    pub(crate) fn assert_dropdown_alignment(w: &Window, cx: &App) {
        let menu = presented(w, cx).expect("dropdown is open");
        let state = menu.read(cx);
        let trigger = state.bounds.get();
        let list = state.scroll.bounds();
        let inset = dp(space::INSET).to_pixels(w.rem_size()) + px(1.);
        assert!(list.size.width > px(0.));
        assert_eq!(list.left() - inset, trigger.left());
        assert_eq!(list.right() + inset, trigger.right());
        println!("PASS dropdown aligned: trigger {trigger:?}, options {list:?}");
    }

    #[cfg(all(target_os = "macos", debug_assertions))]
    pub(crate) fn assert_open_font_menu(w: &Window, cx: &App, p: Palette) {
        let presented = presented(w, cx).expect("font menu open");
        let state = presented.read(cx);
        let trigger = state.bounds.get();
        let list = state.scroll.bounds();
        let rem = w.rem_size();
        let right = list.right() + dp(space::INSET).to_pixels(rem) + px(1.);
        let label: SharedString = "PingFang · Microsoft YaHei".into();
        let required = option_label_width(p, &label, w, cx);
        let room = list.size.width - dp(2. * space::CONTROL + space::ITEM + 14.).to_pixels(rem);
        println!(
            "Font menu right {right:?}, trigger right {:?}, label needs {required}dp in {room:?}",
            trigger.right()
        );
        Self::assert_dropdown_alignment(w, cx);
        assert_eq!(right, trigger.right(), "menu drifted from outer border");
        assert!(
            room >= dp(required).to_pixels(rem),
            "premature label truncation"
        );
    }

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
        let keyed =
            |suffix: &'static str| ElementId::NamedChild(Box::new(id.clone()), suffix.into());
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
            empty_label.hash(&mut ch_hasher);
            for c in &choices {
                c.title.hash(&mut ch_hasher);
                c.search_text.hash(&mut ch_hasher);
                c.icon.hash(&mut ch_hasher);
                c.checked.is_some().hash(&mut ch_hasher);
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
                if s.highlighted.is_none_or(|h| {
                    !s.visible.contains(&h) || s.disabled.get(h).copied().unwrap_or(true)
                }) {
                    s.highlighted = s.first_enabled();
                }
                s.visible.clone()
            })
        } else {
            Vec::new()
        };
        let highlighted = state.read(cx).highlighted;
        let search_entity = state.read(cx).search_input.clone();

        let hover = state.read(cx).hover;
        let dropdown = matches!(trigger, MenuTrigger::Select { .. });
        let trigger_fill = matches!(trigger, MenuTrigger::Select { fill: true, .. });
        let trigger_el = match trigger {
            MenuTrigger::Select {
                label,
                leading_icon,
                fill,
                bg,
            } => {
                let trigger_hover = state.clone();
                let trigger_width = (!fill).then(|| {
                    let mut h = DefaultHasher::new();
                    f32::from(w.rem_size()).to_bits().hash(&mut h);
                    p.fonts.ui.hash(&mut h);
                    leading_icon.hash(&mut h);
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
                        let target =
                            (option_width(max_w, false, true) + 2. + icon_pad).clamp(140., 240.);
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
                            .value(target, MD, EASE_OUT_STRONG, w)
                    })
                });
                let idle_bg = bg.unwrap_or_else(|| p.ink.opacity(if p.dark { 0.08 } else { 0.06 }));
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
                    .on_hover(move |entered, _, cx| {
                        trigger_hover.update(cx, |s, cx| {
                            s.hover(Label::Trigger, *entered);
                            cx.notify();
                        });
                    })
                    .child(p.tabular(menu_label(p, label, 13., p.ink, hover, Label::Trigger)))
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
        let trigger_box = trigger_el.on_click(move |_, w, cx| {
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
            let padding = dp(2. * space::INSET).to_pixels(rem) + px(2.);
            let search_h = if searchable {
                dp(40.).to_pixels(rem) + px(1.)
            } else {
                px(0.)
            };
            // Measure all options, not just a filtered subset. Only placement is
            // recomputed when the window / trigger moves while search is open.
            let mut hash = DefaultHasher::new();
            state.read(cx).filter_choices_hash.hash(&mut hash);
            p.fonts.ui.hash(&mut hash);
            f32::from(rem).to_bits().hash(&mut hash);
            let key = hash.finish();
            let widest = state.update(cx, |s, cx| {
                // Dropdowns already reserve a stable slot for the widest label.
                // Only an action menu needs to grow past its icon button.
                if dropdown {
                    return 0.;
                }
                if let Some((cached, width)) = s.option_width
                    && key == cached
                {
                    return width;
                }
                let mut width = choices
                    .iter()
                    .map(|choice| {
                        let text = option_label_width(p, &choice.title, w, cx);
                        option_width(text, choice.icon.is_some(), is_select)
                    })
                    .fold(0.0_f32, f32::max);
                if choices.is_empty() {
                    width =
                        p.text_width(w, empty_label.clone(), type_size::SMALL, FontWeight::NORMAL)
                            + 32.;
                } else if searchable {
                    width = width.max(176.);
                }
                s.option_width = Some((key, width));
                width
            });
            let desired = size(
                menu_width(bounds.size.width, widest, rem),
                list_height(
                    choices.len(),
                    choices.iter().filter(|c| c.divider).count(),
                    rem,
                ) + search_h
                    + padding,
            );
            let placement = PopupPlacement::fit(
                bounds,
                viewport,
                desired,
                bounds
                    .size
                    .width
                    .max(dp(120.).to_pixels(rem).min(desired.width)),
                anchor,
                rem,
            );
            let popup_anchor = placement.corner;
            let anchor_pos = placement.position;
            let min_w = bounds.size.width.min(placement.size.width);
            let max_list_h = (placement.size.height - search_h - padding).max(px(0.));
            let width = state.update(cx, |s, _| {
                if s.popup_width.is_none() {
                    // On first prepaint GPUI's scroll_to_item still sees the old
                    // viewport. Reveal the checked row from known row heights.
                    let bottom = initial_highlight.map_or(px(0.), |idx| {
                        let rules = choices[..=idx].iter().filter(|c| c.divider).count();
                        rows_height(idx + 1, rules, rem)
                    });
                    scroll.set_offset(point(px(0.), (max_list_h - bottom).min(px(0.))));
                }
                let width = s
                    .popup_width
                    .get_or_insert_with(|| Scalar::at(min_w.into()));
                px(width.value(
                    placement.size.width.into(),
                    MENU_DURATION_MS,
                    EASE_OUT_STRONG,
                    w,
                ))
                .clamp(min_w, placement.size.width)
            });
            let popover_bg = p.popup_background();
            let hover_bg = p.ink.opacity(if p.dark { 0.08 } else { 0.055 });
            let danger_hover = p.red.opacity(if p.dark { 0.16 } else { 0.10 });

            let mut list = col().w_full().min_h_0();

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
                        .h(dp(ROW_HEIGHT))
                        .px(dp(space::CONTROL))
                        .gap(dp(space::ITEM))
                        .rounded(radius::inner(radius::LG, space::INSET))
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
                                        hover_state.update(cx, |s, cx| {
                                            s.hover(Label::Option(i), *entered);
                                            cx.notify();
                                        });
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
                        .child(menu_label(
                            p,
                            title.clone(),
                            type_size::CONTROL,
                            text_color,
                            hover,
                            Label::Option(i),
                        ))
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

                    // One scroll child per choice so dividers cannot shift
                    // the indices used by Home / End / arrow navigation.
                    list = if choice.divider && query.trim().is_empty() {
                        list.child(
                            col()
                                .w_full()
                                .flex_shrink_0()
                                .child(p.divider().my(dp(space::INSET)))
                                .child(item),
                        )
                    } else {
                        list.child(item)
                    };
                }
            }

            let out_state = state.clone();
            let out_bounds = trigger_bounds.clone();
            let mut panel = p
                .popup()
                .id(keyed("popup"))
                .occlude()
                .w(width)
                .min_w(min_w)
                .max_h(placement.size.height)
                .overflow_hidden()
                .p(dp(space::INSET))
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
                        .flex_shrink_0()
                        .pb(dp(space::INSET))
                        .mb(dp(space::INSET))
                        .border_b_1()
                        .border_color(p.line.opacity(0.75))
                        .child(
                            Input::new(&input_state)
                                .prefix(icon("search", 13., p.muted))
                                .cleanable(true)
                                .rounded(radius::inner(radius::LG, space::INSET))
                                .text_size(dp(type_size::SMALL))
                                .h(dp(ROW_HEIGHT)),
                        ),
                );
            }
            panel = panel.child(
                OverlayScroll::new(keyed("list"), p, list)
                    .track_scroll(&scroll)
                    .surface(popover_bg)
                    .h(max_list_h),
            );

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
                        .snap_to_window_with_margin(placement.margin)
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
            surface.hide(w).map(|el| deferred(el).with_priority(3))
        };

        let container = div()
            .flex()
            .flex_col()
            .min_w_0()
            .when(trigger_fill, |d| d.w_full())
            .on_children_prepainted(move |children, w, _| {
                // The trigger's first-class layout bounds include its border.
                let current = w.visual_bounds(children[0]);
                if save_bounds.replace(current) != current && shown {
                    w.request_animation_frame();
                }
            })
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

#[cfg(test)]
mod tests {
    use super::{
        MAX_LIST_HEIGHT, MAX_WIDTH, Menu, State, fold_query, list_height, matches_folded,
        menu_width, option_width,
    };
    use gpui::{Corner, px};

    #[test]
    fn all_triggers_start_right_aligned_and_long_labels_only_expand_to_the_cap() {
        assert_eq!(Menu::DEFAULT_ANCHOR, Corner::TopRight);
        let rem = px(16.);
        assert_eq!(menu_width(px(200.), 64., rem), px(200.));
        assert_eq!(menu_width(px(84.), 64., rem), px(84.));
        assert_eq!(menu_width(px(144.), 260., rem), px(262.));
        assert_eq!(menu_width(px(144.), 700., rem), px(MAX_WIDTH));
        assert_eq!(menu_width(px(490.), 700., rem), px(490.));
        assert_eq!(menu_width(px(144.), 700., px(20.)), px(MAX_WIDTH * 1.25));
        assert_eq!(option_width(48., false, false), 84.);
        assert_eq!(option_width(48., true, true), 128.);
        assert_eq!(option_width(48.1, false, true), 107.);
    }

    #[test]
    fn list_height_counts_dividers_exactly_and_caps_long_menus() {
        assert_eq!(list_height(0, 0, px(16.)), px(52.));
        assert_eq!(list_height(4, 1, px(16.)), px(137.));
        assert_eq!(list_height(30, 4, px(16.)), px(MAX_LIST_HEIGHT));
        assert_eq!(list_height(4, 1, px(20.)), px(171.));
    }

    #[test]
    fn keyboard_navigation_skips_disabled_items_and_follows_filtered_indices() {
        let mut state = State {
            visible: vec![0, 2, 3],
            disabled: vec![false, false, true, false],
            ..State::default()
        };
        state.step(1);
        assert_eq!(state.highlighted, Some(0));
        state.step(1);
        assert_eq!(state.highlighted, Some(3));
        state.step(1);
        assert_eq!(state.highlighted, Some(0));
        state.step(-1);
        assert_eq!(state.highlighted, Some(3));
        state.disabled.fill(true);
        state.step(1);
        assert_eq!(state.highlighted, None);
        let tokens = [fold_query("Été"), fold_query("耳机")];
        assert!(matches_folded("ete", Some("蓝牙耳机"), &tokens));
        assert!(!matches_folded("ete", None, &tokens));
    }
}
