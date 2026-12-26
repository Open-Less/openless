mod art;

pub use art::Wireframe;

use crate::widgets::{Accessible, Palette, col, dp, icon, label, paragraph, radius, row};
use gpui::{prelude::*, *};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    time::Instant,
};

const ENTER_MS: f32 = crate::motion::DURATION_MD_MS;
const REDUCED_ENTER_MS: f32 = crate::motion::REDUCED;
const ENTER_RISE_DP: f32 = 6.0;
const SPIN_PERIOD_MS: f32 = 800.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmptySize {
    Page,
    Card,
    Row,
    Menu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmptyKind {
    FirstUse,
    NoResults,
    AllDone,
    Failed,
    NoAccess,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmptyTone {
    Accent,
    Neutral,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionStyle {
    Primary,
    Secondary,
    Ghost,
}

pub type EmptyActionHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub struct EmptyAction {
    pub id: ElementId,
    pub label: SharedString,
    pub on_press: EmptyActionHandler,
    pub icon: Option<&'static str>,
    pub retry: bool,
    pub busy: bool,
    pub style: Option<ActionStyle>,
}

impl EmptyAction {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        on_press: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            on_press: Rc::new(on_press),
            icon: None,
            retry: false,
            busy: false,
            style: None,
        }
    }

    pub fn retry(mut self, busy: bool) -> Self {
        self.retry = true;
        self.busy = busy;
        self
    }

    #[allow(dead_code)]
    pub fn glyph(mut self, name: &'static str) -> Self {
        self.icon = Some(name);
        self
    }

    #[allow(dead_code)]
    pub fn style(mut self, style: ActionStyle) -> Self {
        self.style = Some(style);
        self
    }
}

#[derive(Clone, Copy, Debug)]
enum Picture {
    None,
    Icon(&'static str),
    Wireframe(Wireframe),
}

#[derive(Default)]
struct EmptyUiState {
    entered: HashMap<(AnyWindowHandle, SharedString), Instant>,
    details_open: HashSet<(AnyWindowHandle, SharedString)>,
    watched: HashSet<AnyWindowHandle>,
    spin_epoch: Option<Instant>,
}

impl Global for EmptyUiState {}

fn ensure_window_cleanup(window: &Window, cx: &mut App) {
    let handle = window.window_handle();
    let need_watch = cx.default_global::<EmptyUiState>().watched.insert(handle);
    if !need_watch {
        return;
    }
    cx.on_window_closed(move |cx| {
        if !cx.windows().contains(&handle) && cx.has_global::<EmptyUiState>() {
            let state = cx.global_mut::<EmptyUiState>();
            state.watched.remove(&handle);
            state.entered.retain(|(w, _), _| *w != handle);
            state.details_open.retain(|(w, _)| *w != handle);
        }
    })
    .detach();
}

fn enter_pose(
    key: &SharedString,
    window: &mut Window,
    cx: &mut App,
) -> (f32, Pixels) {
    if crate::capsule::transitions_disabled() {
        return (1.0, px(0.));
    }
    ensure_window_cleanup(window, cx);
    let handle = window.window_handle();
    let now = Instant::now();
    let started = *cx
        .global_mut::<EmptyUiState>()
        .entered
        .entry((handle, key.clone()))
        .or_insert(now);
    let reduced = crate::capsule::reduced_motion();
    let dur = crate::motion::config().scale_ms(if reduced {
        REDUCED_ENTER_MS
    } else {
        ENTER_MS
    });
    let ms = now.saturating_duration_since(started).as_secs_f32() * 1000.0;
    let t = (ms / dur.max(1.0)).clamp(0.0, 1.0);
    if t < 1.0 {
        window.request_animation_frame();
    }
    let eased = crate::motion::EASE_OUT.at(t);
    let dy = if reduced {
        px(0.)
    } else {
        dp(ENTER_RISE_DP * (1.0 - eased)).to_pixels(window.rem_size())
    };
    (eased, dy)
}

fn spin_turns(window: &mut Window, cx: &mut App) -> f32 {
    if crate::capsule::reduced_motion() || crate::capsule::transitions_disabled() {
        return 0.0;
    }
    ensure_window_cleanup(window, cx);
    let now = Instant::now();
    let epoch = *cx
        .global_mut::<EmptyUiState>()
        .spin_epoch
        .get_or_insert(now);
    window.request_animation_frame();
    let ms = now.saturating_duration_since(epoch).as_secs_f32() * 1000.0;
    (ms / SPIN_PERIOD_MS).fract()
}

pub fn default_tone(kind: EmptyKind) -> EmptyTone {
    match kind {
        EmptyKind::Failed => EmptyTone::Error,
        EmptyKind::AllDone | EmptyKind::NoAccess => EmptyTone::Neutral,
        EmptyKind::FirstUse | EmptyKind::NoResults => EmptyTone::Accent,
    }
}

fn tone_color(tone: EmptyTone, p: Palette) -> Hsla {
    match tone {
        EmptyTone::Accent => p.empty_accent(),
        EmptyTone::Neutral => p.muted,
        EmptyTone::Error => p.red,
    }
}

#[derive(IntoElement)]
pub struct EmptyState {
    id: SharedString,
    size: EmptySize,
    kind: EmptyKind,
    p: Palette,
    title: SharedString,
    description: Option<SharedString>,
    picture: Picture,
    tone: Option<EmptyTone>,
    primary: Option<EmptyAction>,
    secondary: Option<EmptyAction>,
    details: Option<(SharedString, SharedString, SharedString)>,
    min_h: Option<Rems>,
}

impl EmptyState {
    pub fn new(
        id: impl Into<SharedString>,
        size: EmptySize,
        kind: EmptyKind,
        p: Palette,
        title: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            size,
            kind,
            p,
            title: title.into(),
            description: None,
            picture: Picture::None,
            tone: None,
            primary: None,
            secondary: None,
            details: None,
            min_h: None,
        }
    }

    pub fn description(mut self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        if !text.trim().is_empty() {
            self.description = Some(text);
        }
        self
    }

    pub fn icon(mut self, name: &'static str) -> Self {
        self.picture = Picture::Icon(name);
        self
    }

    pub fn wireframe(mut self, wf: Wireframe) -> Self {
        self.picture = Picture::Wireframe(wf);
        self
    }

    #[allow(dead_code)]
    pub fn tone(mut self, tone: EmptyTone) -> Self {
        self.tone = Some(tone);
        self
    }

    pub fn primary(mut self, action: EmptyAction) -> Self {
        self.primary = Some(action);
        self
    }

    pub fn secondary(mut self, action: EmptyAction) -> Self {
        self.secondary = Some(action);
        self
    }

    pub fn details(
        mut self,
        raw: Option<SharedString>,
        show_label: SharedString,
        hide_label: SharedString,
    ) -> Self {
        if let Some(raw) = raw
            && !raw.trim().is_empty()
        {
            self.details = Some((raw, show_label, hide_label));
        }
        self
    }

    pub fn min_h(mut self, h: Rems) -> Self {
        self.min_h = Some(h);
        self
    }

    fn render_action(
        p: Palette,
        action: EmptyAction,
        fallback: ActionStyle,
        compact: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        let style = action.style.unwrap_or(fallback);
        let h = if compact { dp(28.) } else { dp(33.) };
        let px_pad = if compact { dp(10.) } else { dp(14.) };
        let text_size = if compact { dp(12.5) } else { dp(13.) };
        let ink = match style {
            ActionStyle::Primary => p.bg,
            ActionStyle::Secondary => p.ink,
            ActionStyle::Ghost => p.text,
        };
        let base = match style {
            ActionStyle::Primary => p.solid(action.id, p.ink),
            ActionStyle::Secondary => p.control(action.id).bg(p.surface).text_color(p.ink),
            ActionStyle::Ghost => p.control(action.id).text_color(p.text),
        };
        let glyph_el = if action.retry {
            let mut svg_el = icon("refresh", 13.5, ink);
            if action.busy {
                let turns = spin_turns(window, cx);
                svg_el = svg_el.with_transformation(Transformation::rotate(percentage(turns)));
            }
            Some(svg_el)
        } else {
            action.icon.map(|name| icon(name, 13.5, ink))
        };
        let press = action.on_press;
        base.named(action.label.clone())
            .h(h)
            .px(px_pad)
            .text_size(text_size)
            .children(glyph_el)
            .child(action.label)
            .when_else(
                action.busy,
                |d| d.opacity(0.6).cursor_default(),
                |d| d.on_press(move |ev, w, cx| press(ev, w, cx)),
            )
    }

    fn render_details(
        &self,
        window: &Window,
        cx: &mut App,
        centered: bool,
    ) -> Option<Div> {
        if self.kind != EmptyKind::Failed {
            return None;
        }
        let (raw, show_label, hide_label) = self.details.as_ref()?;
        ensure_window_cleanup(window, cx);
        let handle = window.window_handle();
        let state_key = self.id.clone();
        let open = cx
            .global::<EmptyUiState>()
            .details_open
            .contains(&(handle, state_key.clone()));
        let p = self.p;
        let toggle_label = if open {
            hide_label.clone()
        } else {
            show_label.clone()
        };
        let toggle_id = SharedString::from(format!("empty-details-{}", self.id));
        let toggle_shell = row()
            .id(toggle_id.clone())
            .disclosure(toggle_label.clone(), open)
            .rounded(radius::sm())
            .cursor_pointer()
            .hover(move |s| s.bg(p.hover).text_color(p.text))
            .on_press(move |_, w, cx| {
                ensure_window_cleanup(w, cx);
                let key = (w.window_handle(), state_key.clone());
                let set = &mut cx.global_mut::<EmptyUiState>().details_open;
                if !set.remove(&key) {
                    set.insert(key);
                }
                w.refresh();
            });
        let toggle = p
            .morph(
                SharedString::from(format!("empty-details-btn-{}", self.id)),
                toggle_shell,
                toggle_label,
                p.muted,
            )
            .font_size(11.5)
            .font_weight(FontWeight::NORMAL)
            .pad_x(8.)
            .height(24.)
            .trailing(if open { "up" } else { "down" }, 11., p.muted);
        let details_body = open.then(|| {
            div()
                .w_full()
                .pt(dp(8.))
                .when(centered, |d| d.flex().justify_center())
                .child(
                    div()
                        .w_full()
                        .max_w(dp(420.))
                        .rounded(radius::sm())
                        .bg(p.surface)
                        .border_1()
                        .border_color(p.line)
                        .px(dp(12.))
                        .py(dp(8.))
                        .text_left()
                        .child(
                            paragraph(raw.clone(), 11.5, p.secondary)
                                .font_family(p.fonts.code),
                        ),
                )
        });
        Some(
            col()
                .w_full()
                .when(centered, |d| d.items_center())
                .child(toggle)
                .child(crate::motion::Disclosure {
                    id: SharedString::from(format!("empty-details-body-{}", self.id)).into(),
                    body: details_body,
                }),
        )
    }
}

impl RenderOnce for EmptyState {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.p;
        let resolved_tone = self.tone.unwrap_or_else(|| default_tone(self.kind));
        let color = tone_color(resolved_tone, p);
        let is_live = matches!(self.kind, EmptyKind::NoResults | EmptyKind::Failed);
        let is_alert = self.kind == EmptyKind::Failed;
        let anim_key: SharedString = format!("{}:{:?}", self.id, self.kind).into();
        let (alpha, dy) = enter_pose(&anim_key, window, cx);
        let allow_actions = self.kind != EmptyKind::AllDone && self.size != EmptySize::Menu;

        let title_for_a11y = self.title.clone();
        let details = self.render_details(window, cx, self.size == EmptySize::Page);

        let content: Div = match self.size {
            EmptySize::Menu => {
                let text = label(self.title, 12.5, p.muted);
                let text = if is_live {
                    crate::access::status_text(text, &title_for_a11y, is_alert)
                } else {
                    text
                };
                row()
                    .w_full()
                    .justify_center()
                    .py(dp(16.))
                    .px(dp(10.))
                    .child(text)
            }
            EmptySize::Row => {
                let mut actions = Vec::new();
                if allow_actions {
                    if let Some(a) = self.primary {
                        actions.push(Self::render_action(
                            p,
                            a,
                            ActionStyle::Ghost,
                            true,
                            window,
                            cx,
                        ));
                    }
                    if let Some(a) = self.secondary {
                        actions.push(Self::render_action(
                            p,
                            a,
                            ActionStyle::Ghost,
                            true,
                            window,
                            cx,
                        ));
                    }
                }
                let title_node = paragraph(self.title, 13., p.muted);
                let title_node = if is_live {
                    crate::access::status_text(title_node, &title_for_a11y, is_alert)
                } else {
                    title_node
                };
                col()
                    .w_full()
                    .gap(dp(8.))
                    .px(dp(12.))
                    .py(dp(12.))
                    .min_h(self.min_h.unwrap_or_else(|| dp(44.)))
                    .justify_center()
                    .rounded(radius::md())
                    .bg(if self.kind == EmptyKind::Failed {
                        p.red.opacity(0.06)
                    } else {
                        p.surface.opacity(0.55)
                    })
                    .border_1()
                    .border_color(if self.kind == EmptyKind::Failed {
                        p.red.opacity(0.28)
                    } else {
                        p.line
                    })
                    .child(
                        row()
                            .w_full()
                            .justify_between()
                            .gap(dp(10.))
                            .child(div().flex_1().min_w_0().child(title_node))
                            .when(!actions.is_empty(), |d| {
                                d.child(row().gap(dp(6.)).flex_shrink_0().children(actions))
                            }),
                    )
                    .children(details)
            }
            EmptySize::Card => {
                let tile_bg = match resolved_tone {
                    EmptyTone::Error => p.red.opacity(0.10),
                    EmptyTone::Neutral => p.surface,
                    EmptyTone::Accent => color.opacity(if p.dark { 0.14 } else { 0.11 }),
                };
                let tile_border = match resolved_tone {
                    EmptyTone::Error => p.red.opacity(0.26),
                    EmptyTone::Neutral => p.line,
                    EmptyTone::Accent => color.opacity(if p.dark { 0.24 } else { 0.18 }),
                };
                let pic = match self.picture {
                    Picture::Icon(name) => Some(
                        row()
                            .size(dp(40.))
                            .rounded(radius::sm())
                            .bg(tile_bg)
                            .border_1()
                            .border_color(tile_border)
                            .justify_center()
                            .flex_shrink_0()
                            .child(art::duotone_picture(name, 22., color)),
                    ),
                    Picture::Wireframe(wf) => Some(art::wireframe(wf, p)),
                    Picture::None => None,
                };
                let mut actions = Vec::new();
                if allow_actions {
                    if let Some(a) = self.primary {
                        actions.push(Self::render_action(
                            p,
                            a,
                            ActionStyle::Ghost,
                            true,
                            window,
                            cx,
                        ));
                    }
                    if let Some(a) = self.secondary {
                        actions.push(Self::render_action(
                            p,
                            a,
                            ActionStyle::Ghost,
                            true,
                            window,
                            cx,
                        ));
                    }
                }
                let title_node = paragraph(self.title, 13.5, p.ink)
                    .text_wrap_balance()
                    .font_weight(FontWeight::MEDIUM);
                let title_node = if is_live {
                    crate::access::status_text(title_node, &title_for_a11y, is_alert)
                } else {
                    title_node
                };
                col()
                    .w_full()
                    .gap(dp(8.))
                    .px(dp(16.))
                    .py(dp(12.))
                    .min_h(self.min_h.unwrap_or_else(|| dp(62.)))
                    .justify_center()
                    .rounded(radius::md())
                    .bg(if self.kind == EmptyKind::Failed {
                        p.red.opacity(0.06)
                    } else {
                        p.bg
                    })
                    .border_1()
                    .border_color(if self.kind == EmptyKind::Failed {
                        p.red.opacity(0.26)
                    } else {
                        p.line
                    })
                    .child(
                        row()
                            .w_full()
                            .gap(dp(12.))
                            .children(pic)
                            .child(div().flex_1().min_w_0().child(title_node))
                            .when(!actions.is_empty(), |d| {
                                d.child(row().gap(dp(6.)).flex_shrink_0().children(actions))
                            }),
                    )
                    .children(details)
            }
            EmptySize::Page => {
                let pic = match self.picture {
                    Picture::Wireframe(wf) => Some(art::wireframe(wf, p)),
                    Picture::Icon(name) => Some(art::duotone_picture(name, 48., color)),
                    Picture::None => None,
                };
                let primary_style = match self.kind {
                    EmptyKind::FirstUse | EmptyKind::NoAccess => ActionStyle::Primary,
                    EmptyKind::NoResults | EmptyKind::Failed => ActionStyle::Secondary,
                    EmptyKind::AllDone => ActionStyle::Ghost,
                };
                let secondary_style = match self.kind {
                    EmptyKind::FirstUse => ActionStyle::Secondary,
                    _ => ActionStyle::Ghost,
                };
                let mut actions = Vec::new();
                if allow_actions {
                    if let Some(a) = self.primary {
                        actions.push(Self::render_action(
                            p,
                            a,
                            primary_style,
                            false,
                            window,
                            cx,
                        ));
                    }
                    if let Some(a) = self.secondary {
                        actions.push(Self::render_action(
                            p,
                            a,
                            secondary_style,
                            false,
                            window,
                            cx,
                        ));
                    }
                }
                let title_node = paragraph(self.title, 15., p.ink)
                    .text_wrap_balance()
                    .flex_shrink_0()
                    .font_family(p.fonts.title)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_center();
                let title_node = if is_live {
                    crate::access::status_text(title_node, &title_for_a11y, is_alert)
                } else {
                    title_node
                };
                let mut top_spacer = div().min_h(dp(16.));
                top_spacer.style().flex_grow = Some(2.0);
                let mut bottom_spacer = div().min_h(dp(24.));
                bottom_spacer.style().flex_grow = Some(3.0);

                col()
                    .flex_1()
                    .w_full()
                    .when_some(self.min_h, |d, h| d.min_h(h))
                    .items_center()
                    .px(dp(24.))
                    .child(top_spacer)
                    .child(
                        col()
                            .w_full()
                            .max_w(dp(380.))
                            .items_center()
                            .gap(dp(9.))
                            .text_center()
                            .flex_shrink_0()
                            .when_some(pic, |d, el| d.child(div().mb(dp(4.)).child(el)))
                            .child(title_node)
                            .when_some(self.description, |d, desc| {
                                d.child(
                                    p.body(desc, 13., p.muted)
                                        .max_w(Palette::prose_max_w(13., 26.))
                                        .text_center()
                                        .flex_shrink_0(),
                                )
                            })
                            .when(!actions.is_empty(), |d| {
                                d.child(
                                    row()
                                        .mt(dp(5.))
                                        .gap(dp(8.))
                                        .flex_wrap()
                                        .justify_center()
                                        .children(actions),
                                )
                            })
                            .children(details),
                    )
                    .child(bottom_spacer)
            }
        };

        if alpha >= 0.999 && dy == px(0.) {
            content.into_any_element()
        } else {
            crate::motion::project(content, 1.0, point(px(0.), dy), alpha, false).into_any_element()
        }
    }
}

impl crate::shell::Workspace {
    pub(crate) fn empty_state(
        &self,
        id: impl Into<SharedString>,
        size: EmptySize,
        kind: EmptyKind,
        title: impl Into<SharedString>,
    ) -> EmptyState {
        EmptyState::new(id, size, kind, self.p, title)
    }

    pub(crate) fn empty_failed(
        &self,
        id: impl Into<SharedString>,
        size: EmptySize,
        scope: crate::error_map::ErrorScope,
        raw: &str,
        busy: bool,
        on_retry: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> EmptyState {
        let mapped = crate::error_map::map_error(&self.lang, scope, raw);
        let id: SharedString = id.into();
        let retry_id = SharedString::from(format!("retry-{id}"));
        let glyph = if mapped.is_offline {
            "wifi-off"
        } else {
            "circle-alert"
        };
        EmptyState::new(id, size, EmptyKind::Failed, self.p, mapped.title)
            .description(mapped.description)
            .icon(glyph)
            .primary(
                EmptyAction::new(retry_id, self.t("emptyStates.tryAgain"), on_retry).retry(busy),
            )
            .details(
                mapped.details,
                self.t("emptyStates.showDetails"),
                self.t("emptyStates.hideDetails"),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{EmptyKind, EmptyTone, default_tone};
    use std::collections::HashMap;

    #[test]
    fn default_tones_match_empty_state_rules() {
        assert_eq!(default_tone(EmptyKind::FirstUse), EmptyTone::Accent);
        assert_eq!(default_tone(EmptyKind::NoResults), EmptyTone::Accent);
        assert_eq!(default_tone(EmptyKind::AllDone), EmptyTone::Neutral);
        assert_eq!(default_tone(EmptyKind::NoAccess), EmptyTone::Neutral);
        assert_eq!(default_tone(EmptyKind::Failed), EmptyTone::Error);
    }

    #[test]
    fn all_duotone_svg_assets_are_static_and_free_of_css_vars() {
        let icons: HashMap<String, String> =
            serde_json::from_str(include_str!("../../assets/duotone-icons.json"))
                .expect("valid duotone-icons.json");
        for required in [
            "mic",
            "heart",
            "sparkles",
            "cloud-upload",
            "chart-bar",
            "layers",
            "circle-check",
            "circle-alert",
            "wifi-off",
            "lock",
            "cpu",
            "arrow-left-right",
            "app-window",
            "search",
            "video-off",
        ] {
            let svg = icons
                .get(required)
                .unwrap_or_else(|| panic!("missing duotone icon: {required}"));
            assert!(svg.starts_with("<svg "), "invalid svg header for {required}");
            assert!(svg.ends_with("</svg>"), "invalid svg footer for {required}");
            assert!(!svg.contains("var("), "leftover CSS var in {required}");
            assert!(
                !svg.contains("currentColor"),
                "leftover currentColor in {required}"
            );
            assert!(
                svg.contains("fill-opacity=\"0.38\""),
                "missing 38% duotone body layer in {required}"
            );
        }
    }
}
