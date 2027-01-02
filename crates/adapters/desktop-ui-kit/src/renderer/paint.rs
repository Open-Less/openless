mod capsule;
mod chart;
mod illustrations;
mod layout;
mod menus;
mod motion;
mod scroll;
mod visibility;
pub(super) use menus::Anchors;
pub(super) use motion::Motion;
pub(super) use visibility::Visible;
mod typefaces;
use super::{
    gpui::{
        Animation, AnimationExt, AnyElement, Div, FontWeight, Hsla, Stateful, black, canvas,
        pulsating_between, px, relative, rgb, transparent_black,
    },
    *,
};
use crate::{Axis, Layout};
use crate::{
    Button, Palette, Tone,
    std::{format, time::Duration},
};

fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}

struct DraggedRow {
    owner: gpui::EntityId,
    group: Id,
    source: Id,
    label: String,
}

struct RowHint(String);
impl Render for RowHint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .bg(rgb(0x27272a))
            .text_color(rgb(0xffffff))
            .rounded(px(8.))
            .px(px(10.))
            .py(px(6.))
            .child(self.0.clone())
    }
}

#[derive(Clone)]
struct Style {
    visible: Visible,
    icon_owner: Option<Id>,
    numbers: motion::Numbers,
    paper: u32,
    fonts: typefaces::Faces,
    selected: Option<chart::Selected>,
    p: Palette,
    dark: bool,
    animated: bool,
    profile: Rc<crate::MotionProfile>,
    scale: crate::Scale,
}

struct Hint {
    label: String,
    ink: u32,
    surface: u32,
    size: gpui::Pixels,
}
impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .max_w(self.size * 26.)
            .px(self.size * 0.78)
            .py(self.size * 0.54)
            .bg(rgb(self.surface))
            .rounded(self.size * 0.55)
            .text_size(self.size)
            .text_color(rgb(self.ink))
            .shadow_sm()
            .child(self.label.clone())
    }
}

impl Style {
    fn hint(&self, row: Stateful<Div>, label: String) -> Stateful<Div> {
        let p = self.p;
        let size = self.dp(13.);
        row.tooltip(move |_, cx| {
            cx.new(|_| Hint {
                label: label.clone(),
                ink: p.background,
                surface: p.ink,
                size,
            })
            .into()
        })
    }
    fn hairline(&self) -> Hsla {
        color(self.p.ink).opacity(if self.dark { 0.10 } else { 0.075 })
    }
    fn dp(&self, value: f32) -> gpui::Pixels {
        px(self.scale.points(value))
    }

    fn colors(&self, tone: Tone) -> (Hsla, Hsla) {
        let p = self.p;
        let subtle = color(p.subtle);
        let tint = |hex, day, night| {
            color(p.card).blend(color(hex).opacity(if self.dark { night } else { day }))
        };
        match tone {
            Tone::Neutral => (color(p.text), color(p.surface)),
            Tone::Accent => (color(p.blue), color(p.card).blend(subtle)),
            Tone::Warning => (color(p.warning), color(p.warning_fill)),
            Tone::Danger => (color(p.danger), tint(p.red, 0.10, 0.18)),
            Tone::Success => (color(p.green), tint(p.green, 0.12, 0.16)),
            Tone::Muted => (color(p.muted), color(p.background)),
        }
    }

    fn button(&self, variant: Button, enabled: bool) -> (Hsla, Hsla, Hsla) {
        let p = self.p;
        let none = transparent_black();
        if !enabled {
            return (color(p.disabled_text), color(p.disabled), none);
        }
        match variant {
            Button::Primary => (color(p.background), color(p.ink), none),
            Button::Secondary => (color(p.text), color(p.button), color(p.button_border)),
            Button::Ghost => (color(p.text), none, none),
            Button::Destructive => {
                let (fg, bg) = self.colors(Tone::Danger);
                (fg, bg, fg.opacity(0.24))
            }
            Button::Subtle => (color(p.blue), color(p.subtle), none),
        }
    }

    fn animate(&self, id: Id, element: impl IntoElement + 'static) -> AnyElement {
        self.transition(
            id,
            crate::MotionCue::new(crate::MotionKind::Toast, 0),
            element.into_any_element(),
        )
    }

    fn panel(&self) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(self.dp(tokens::SPACE[1]))
            .p(self.dp(tokens::SPACE[1]))
            .bg(rgb(self.p.popup))
            .rounded(self.dp(tokens::RADIUS[3]))
            .shadow_lg()
            .border_1()
            .border_color(color(self.p.ink).opacity(if self.dark { 0.10 } else { 0.075 }))
    }
}

impl Surface {
    pub(super) fn paint(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let scene = &self.ui.scene;
        self.motion.start_frame();
        let style = Style {
            visible: self.visible.clone(),
            icon_owner: None,
            numbers: self.motion.numbers.clone(),
            paper: scene.theme.palette().background,
            fonts: typefaces::Faces::resolve(scene.typography.fonts, cx),
            selected: None,
            p: scene.theme.palette(),
            dark: scene.theme == Theme::Dark,
            scale: scene.scale,
            animated: !scene.reduce_motion,
            profile: Rc::new(scene.motion.clone()),
        };
        let panel = scene.dialog.is_some();
        let base = if self.overlay {
            transparent_black()
        } else {
            color(style.p.background).opacity(if cfg!(target_os = "macos") { 0.9 } else { 1. })
        };
        window.set_rem_size(style.dp(16.));
        let body = if let [
            Control {
                kind: Kind::Group(axis, children),
                id,
                layout,
                enabled,
                ..
            },
        ] = scene.body.as_slice()
        {
            let root = style
                .frame(*id, *axis, *layout)
                .when_some(self.scrolls.get(id), |el, scroll| el.track_scroll(scroll))
                .size_full();
            self.track(
                Some(*id),
                self.compose(
                    root,
                    (*axis, children),
                    *enabled && !panel,
                    &style,
                    window,
                    cx,
                )
                .into_any_element(),
            )
        } else {
            let body = div()
                .id("body")
                .track_scroll(&self.page_scroll)
                .size_full()
                .overflow_y_scroll()
                .when(!self.overlay, |el| el.p(style.dp(tokens::SPACE[5])))
                .child(self.stack(&scene.body, !panel, &style, window, cx))
                .into_any_element();
            if panel { body } else { self.track(None, body) }
        };
        let mut root = div()
            .relative()
            .size_full()
            .font_family(style.fonts.ui)
            .text_size(style.dp(tokens::TYPE[3]))
            .text_color(rgb(style.p.text))
            .bg(base)
            .track_focus(&self.focus)
            // NativeInput resolves secondary-Enter as an action before
            // dispatching ordinary key events, including in multiline fields.
            .capture_action(cx.listener(
                |this, action: &gpui_component::input::Enter, window, cx| {
                    if action.secondary
                        && !this.composing(window, cx)
                        && let Some(intent) = this.ui.input(Input::Shortcut(Shortcut::CommandEnter))
                    {
                        cx.stop_propagation();
                        window.prevent_default();
                        (this.intent)(intent);
                        cx.notify();
                    }
                },
            ))
            .capture_key_down(cx.listener(Self::key_down))
            .child(body);
        #[cfg(target_os = "macos")]
        if !self.overlay && !panel {
            root = root.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .right_0()
                    .h(px(32.))
                    .on_mouse_down(gpui::MouseButton::Left, |event, window, _| {
                        if event.click_count == 2 {
                            window.titlebar_double_click();
                        } else {
                            super::accessibility::drag_titlebar(window);
                        }
                    }),
            );
        }
        if let Some(label) = self.ui.calendar_label() {
            let mouse = window.mouse_position();
            let x = mouse
                .x
                .min(window.viewport_size().width - style.dp(235.))
                .max(style.dp(8.));
            let y = (mouse.y - style.dp(50.)).max(style.dp(8.));
            root = root.child(
                div()
                    .absolute()
                    .left(x)
                    .top(y)
                    .px(style.dp(10.))
                    .py(style.dp(7.))
                    .rounded(style.dp(7.))
                    .bg(rgb(style.p.ink))
                    .text_color(rgb(style.p.background))
                    .text_size(style.dp(13.))
                    .shadow_sm()
                    .child(label.to_owned()),
            );
        }
        if let Some(dialog) = &scene.dialog {
            root = root.child(self.dialog_layer(dialog, &style, window, cx));
        }
        if let Some(menu) = self.open_choices(&style, window, cx) {
            root = root.child(menu);
        }
        self.anchors.begin_frame();
        root.child(self.visible.publish(cx)).into_any_element()
    }

    fn stack(
        &self,
        items: &[Control],
        active: bool,
        s: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let out = div().flex().flex_col().w_full().gap(s.dp(tokens::SPACE[1]));
        self.compose(out, (Axis::Column, items), active, s, window, cx)
    }

    fn compose<T: ParentElement>(
        &self,
        mut out: T,
        (axis, items): (Axis, &[Control]),
        active: bool,
        s: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> T {
        for c in items {
            let style = c
                .layout
                .background
                .map(|paper| Style { paper, ..s.clone() });
            let s = style.as_ref().unwrap_or(s);
            let id = c.id;
            let enabled = active && c.enabled;
            let p = s.p;
            let label = c.label.clone();
            let focused = self.ui.focused() == Some(id);
            let ring = color(p.accent).opacity(if s.dark { 0.55 } else { 0.45 });
            let tooltip = c.tooltip.clone();
            let hover = c.layout.hover.unwrap_or(p.hover);
            let pressed = c
                .layout
                .pressed
                .map(color)
                .unwrap_or_else(|| color(p.ink).opacity(if s.dark { 0.18 } else { 0.14 }));
            let control = match &c.kind {
                Kind::ColumnChart { columns, compact } => s.chart(id, columns, *compact, false),
                Kind::UsageChart { columns, tight } => s.chart(id, columns, *tight, true),
                Kind::Png(bytes) => gpui::img(crate::std::sync::Arc::new(gpui::Image::from_bytes(
                    gpui::ImageFormat::Png,
                    bytes.to_vec(),
                )))
                .size_full()
                .into_any_element(),
                Kind::Segments(items) => {
                    let selected = chart::Selected::default();
                    let row = s.segments(id, selected.clone());
                    let track = Style {
                        selected: Some(selected),
                        ..s.clone()
                    };
                    self.compose(row, (Axis::Row, items), enabled, &track, window, cx)
                        .into_any_element()
                }
                Kind::Segment {
                    active: selected,
                    compact,
                } => div()
                    .id(("segment", id))
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(s.dp(26.))
                    .px(s.dp(if *compact { 6. } else { 12. }))
                    .gap(s.dp(4.))
                    .text_size(s.dp(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .rounded(s.dp(8.))
                    .whitespace_nowrap()
                    .flex_none()
                    .text_color(rgb(if *selected { p.ink } else { p.muted }))
                    .when(!*selected && enabled, |el| {
                        el.hover(move |st| st.bg(rgb(hover)).text_color(rgb(p.ink)))
                    })
                    .when(focused, |el| el.border_1().border_color(ring))
                    .when(enabled, |el| {
                        el.cursor_pointer()
                            .active(move |st| st.bg(pressed))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.send(Input::Press(id), window, cx)
                            }))
                    })
                    .when_some(s.selected.clone().filter(|_| *selected), |el, target| {
                        el.child(
                            canvas(
                                move |rect, _, _| target.set(Some((id, rect))),
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        )
                    })
                    .child(label)
                    .into_any_element(),
                Kind::ActionGroup(direction, children) => {
                    let owner = cx.entity_id();
                    let group = s
                        .frame(id, *direction, c.layout)
                        .child(self.anchors.measure(id))
                        .when(enabled, |el| {
                            self.motion
                                .target(el, id, c.layout.hover_input, s.animated, cx)
                        })
                        .when_some(self.scrolls.get(&id), |el, scroll| el.track_scroll(scroll))
                        .when_some(c.layout.reorder.filter(|_| enabled), |el, group| {
                            el.on_drag(
                                DraggedRow {
                                    owner,
                                    group,
                                    source: id,
                                    label: label.clone(),
                                },
                                |row, _, _, cx| cx.new(|_| RowHint(row.label.clone())),
                            )
                            .drag_over::<DraggedRow>(move |style, drag, _, _| {
                                if drag.owner == owner && drag.group == group && drag.source != id {
                                    style.bg(rgb(p.active))
                                } else {
                                    style
                                }
                            })
                            .on_drop(cx.listener(
                                move |this, drag: &DraggedRow, window, cx| {
                                    if drag.owner == owner && drag.group == group {
                                        this.send(Input::Move(drag.source, id), window, cx);
                                    }
                                },
                            ))
                        })
                        .when_some(tooltip.clone(), |el, t| s.hint(el, t))
                        .when(focused, |el| el.border_1().border_color(ring))
                        .when(enabled, |el| {
                            el.cursor_pointer()
                                .when(c.layout.pointer_fill, |el| {
                                    el.hover(move |el| el.bg(rgb(hover)))
                                        .active(move |el| el.bg(pressed))
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.send(Input::Press(id), window, cx);
                                }))
                        });
                    let child_style = Style {
                        icon_owner: enabled.then_some(id),
                        ..s.clone()
                    };
                    self.compose(
                        group,
                        (*direction, children),
                        enabled,
                        &child_style,
                        window,
                        cx,
                    )
                    .into_any_element()
                }
                Kind::Group(direction, children) => {
                    let group = s
                        .frame(id, *direction, c.layout)
                        .when(c.layout.hover_input && enabled, |el| {
                            el.on_hover(cx.listener(move |this, over: &bool, window, cx| {
                                this.send(Input::Hover(id, *over), window, cx)
                            }))
                        })
                        .when_some(self.scrolls.get(&id), |el, scroll| el.track_scroll(scroll))
                        .when_some(tooltip.clone(), |el, t| s.hint(el, t))
                        .when_some(c.layout.hover, |el, h| el.hover(move |st| st.bg(rgb(h))));
                    if let Some(disclosure) = c.layout.disclosure {
                        let phase =
                            self.motion
                                .disclosure(id, disclosure.expanded, s.animated, window);
                        let frame = div()
                            .overflow_hidden()
                            .flex_shrink_0()
                            .h(s.dp(disclosure.extent * phase))
                            .opacity(phase);
                        if phase <= 0. {
                            frame.into_any_element()
                        } else {
                            let content = self.compose(
                                group,
                                (*direction, children),
                                enabled && disclosure.expanded,
                                s,
                                window,
                                cx,
                            );
                            frame.child(content).into_any_element()
                        }
                    } else {
                        self.compose(group, (*direction, children), enabled, s, window, cx)
                            .into_any_element()
                    }
                }
                Kind::CalendarDay { .. } => div()
                    .id(("day", id))
                    .size_full()
                    .child(s.calendar_cell(c.layout, self.ui.calendar_active(id)))
                    .when(enabled, |el| {
                        el.cursor_pointer()
                            .on_hover(cx.listener(move |this, active: &bool, window, cx| {
                                this.send(Input::Hover(id, *active), window, cx)
                            }))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.send(Input::Press(id), window, cx)
                            }))
                    })
                    .into_any_element(),
                Kind::Progress(value) => div()
                    .w_full()
                    .h(s.dp(6.))
                    .rounded_full()
                    .bg(rgb(p.line))
                    .child(
                        div()
                            .w(relative(value.clamp(0., 1.)))
                            .h_full()
                            .rounded_full()
                            .bg(rgb(p.blue)),
                    )
                    .into_any_element(),
                Kind::MotionCurve(kind) => s.motion_curve(*kind),
                Kind::Slider { min, max, value } => {
                    let ratio = ((*value as f64 - *min as f64)
                        / (*max as f64 - *min as f64).max(1.))
                        as f32;
                    div()
                        .flex()
                        .w_full()
                        .gap(s.dp(12.))
                        .items_center()
                        .h(s.dp(28.))
                        .when(!c.layout.hide_label, |el| el.child(label))
                        .child(progress(id, s, ratio, enabled, cx).when_some(
                            c.layout.slider_default,
                            |el, tick| {
                                let initial = ((tick as f64 - *min as f64)
                                    / (*max as f64 - *min as f64).max(1.))
                                    as f32;
                                el.child(
                                    div()
                                        .absolute()
                                        .left(relative(initial.clamp(0., 1.)))
                                        .top(s.dp(5.))
                                        .w(s.dp(1.5))
                                        .h(s.dp(14.))
                                        .bg(rgb(s.p.muted)),
                                )
                            },
                        ))
                        .when(c.layout.slider_default.is_none(), |el| {
                            el.child(value.to_string())
                        })
                        .into_any_element()
                }
                Kind::Text(text) => {
                    let mut spec = *text;
                    if axis == Axis::Row
                        && !c.layout.grow
                        && c.layout.width.is_none()
                        && c.layout.width_fraction.is_none()
                        && c.layout.max_width.is_none()
                        && !spec.selectable
                        && spec.clamp_lines.is_none()
                    {
                        spec.nowrap = true;
                    }
                    s.text(id, label, spec, window, cx)
                }
                Kind::Timeline {
                    position_ms,
                    duration_ms,
                } => progress(
                    id,
                    s,
                    (*position_ms as f32) / (*duration_ms).max(1) as f32,
                    enabled,
                    cx,
                )
                .h(s.dp(26.))
                .into_any_element(),
                Kind::Tutorial { .. } => self.movie_view(id),
                Kind::Diff(parts) => s.diff(parts),
                Kind::DiffEditor {
                    value,
                    changes,
                    rows,
                } => {
                    if focused {
                        self.field(id, enabled, cx)
                    } else {
                        let preview = div()
                            .id(("preview", id))
                            .w_full()
                            .min_w_0()
                            .min_h(s.dp(30.))
                            .max_h(s.dp(22. * (*rows).max(1) as f32))
                            .overflow_y_scroll()
                            .line_height(s.dp(22.))
                            .text_size(s.dp(15.))
                            .when(enabled, |el| {
                                el.cursor_text().on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.send(Input::Press(id), window, cx);
                                    },
                                ))
                            });
                        if changes.is_empty() {
                            preview.child(value.clone()).into_any_element()
                        } else {
                            preview.child(s.diff(changes)).into_any_element()
                        }
                    }
                }
                Kind::TranscriptRail { font_size } => {
                    s.rail(id, &label, *font_size, c.layout.tint, window)
                }
                Kind::Spinner => {
                    capsule::spinner(id, color(c.layout.tint.unwrap_or(p.blue)), s.animated)
                }
                Kind::Sweep { progress } => capsule::sweep(id, *progress, s.dark, s.animated),
                Kind::Meter(levels) if levels.len() == 11 && c.layout.tint.is_some() => {
                    capsule::signal(levels, color(c.layout.tint.unwrap_or(p.blue)))
                }
                Kind::Meter(levels) => s.bars(levels, true),
                Kind::Bars(levels) => s.bars(levels, false),
                Kind::Illustration(art) => s.illustration(*art),
                Kind::Image(key) => s.image(
                    key,
                    c.layout.tint,
                    self.motion.transform(s.icon_owner, key, s, window),
                ),
                Kind::TextInput { .. }
                | Kind::Multiline { .. }
                | Kind::Password { .. }
                | Kind::Dropdown { .. } => {
                    let field = div()
                        .relative()
                        .flex()
                        .flex_col()
                        .w_full()
                        .gap(s.dp(4.))
                        .text_size(s.dp(tokens::TYPE[2]))
                        .when(!c.layout.hide_label, |el| el.child(label))
                        .child(self.field(id, enabled, cx))
                        .child(self.anchors.measure(id));
                    field.into_any_element()
                }
                Kind::Tag(tone) => {
                    let (ink, fill) = s.colors(*tone);
                    div()
                        .rounded(s.dp(8.))
                        .bg(fill)
                        .text_color(ink)
                        .text_size(s.dp(12.))
                        .px(s.dp(8.))
                        .py(s.dp(4.))
                        .child(label)
                        .into_any_element()
                }
                Kind::Skeleton => {
                    let block = div()
                        .h(s.dp(16.))
                        .w_full()
                        .rounded(s.dp(8.))
                        .bg(rgb(p.line));
                    if s.animated {
                        block
                            .with_animation(
                                ("skeleton", id),
                                Animation::new(Duration::from_millis(1200))
                                    .repeat()
                                    .with_easing(pulsating_between(0.45, 1.)),
                                |el, t| el.opacity(t),
                            )
                            .into_any_element()
                    } else {
                        block.into_any_element()
                    }
                }
                Kind::Empty(detail) => div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .items_center()
                    .p(s.dp(32.))
                    .gap(s.dp(8.))
                    .child(
                        div()
                            .text_size(s.dp(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.ink))
                            .child(label),
                    )
                    .child(div().text_color(rgb(p.muted)).child(detail.clone()))
                    .into_any_element(),
                _ => {
                    let variant = match c.kind {
                        Kind::Button(variant) | Kind::IconButton { variant, .. } => variant,
                        _ => Button::Ghost,
                    };
                    let (ink, fill, border) = s.button(variant, c.enabled);
                    let mut row = div()
                        .id(("action", id))
                        .relative()
                        .child(self.anchors.measure(id))
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(s.dp(8.))
                        .h(s.dp(c.layout.height.unwrap_or(tokens::CONTROL_HEIGHT)))
                        .px(s.dp(if matches!(variant, Button::Primary) {
                            16.
                        } else {
                            12.
                        }))
                        .whitespace_nowrap()
                        .flex_shrink_0()
                        .border_1()
                        .border_color(if focused { ring } else { border })
                        .rounded(s.dp(if c.layout.radius > 0. {
                            c.layout.radius
                        } else {
                            tokens::RADIUS_MD
                        }))
                        .text_size(s.dp(tokens::TYPE[2]))
                        .font_weight(FontWeight::MEDIUM)
                        .bg(fill)
                        .text_color(ink)
                        .when_some(
                            tooltip.clone().or_else(|| {
                                matches!(
                                    &c.kind,
                                    Kind::IconButton {
                                        icon_only: true,
                                        ..
                                    }
                                )
                                .then(|| label.clone())
                            }),
                            |el, t| s.hint(el, t),
                        );
                    if enabled {
                        row = row
                            .cursor_pointer()
                            .hover(move |el| match variant {
                                Button::Primary => el.opacity(0.86),
                                Button::Secondary | Button::Ghost => {
                                    el.bg(rgb(hover)).text_color(rgb(p.ink))
                                }
                                _ => el.opacity(0.84),
                            })
                            .active(move |el| {
                                if matches!(variant, Button::Primary) {
                                    el.opacity(0.66)
                                } else {
                                    el.bg(pressed)
                                }
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.send(Input::Press(id), window, cx)
                            }));
                    } else if !c.enabled {
                        row = row.cursor_not_allowed();
                    }
                    match &c.kind {
                        Kind::IconButton {
                            icon,
                            active,
                            icon_only,
                            ..
                        } => {
                            let row = row
                                .when(enabled, |el| {
                                    self.motion.target(el, id, false, s.animated, cx)
                                })
                                .when(*active, |el| el.bg(rgb(p.active)).text_color(rgb(p.ink)))
                                .gap(s.dp(8.))
                                .when(*icon_only, |el| {
                                    el.px(s.dp(0.)).w(s.dp(c.layout.width.unwrap_or(28.)))
                                })
                                .when(!*icon_only && matches!(variant, Button::Ghost), |el| {
                                    el.justify_start()
                                        .when(axis == Axis::Column, |el| el.w_full())
                                        .px(s.dp(10.))
                                        .text_size(s.dp(15.))
                                })
                                .when(!icon.is_empty(), |el| {
                                    el.child(
                                        gpui::svg()
                                            .path(format!("icons/{icon}.svg"))
                                            .with_transformation(self.motion.transform(
                                                Some(id),
                                                icon,
                                                s,
                                                window,
                                            ))
                                            .size(s.dp(16.))
                                            .text_color(c.layout.tint.map(color).unwrap_or(ink))
                                            .flex_shrink_0(),
                                    )
                                });
                            row.when(!*icon_only, |el| el.child(div().truncate().child(label)))
                                .into_any_element()
                        }
                        Kind::Checkbox(on) => row
                            .justify_start()
                            .px(s.dp(0.))
                            .child(s.checkbox(*on))
                            .when(!c.layout.hide_label, |el| el.child(label))
                            .into_any_element(),
                        Kind::Toggle(on) => row
                            .when(c.layout.hide_label, |el| el.px(s.dp(0.)))
                            .when(axis == Axis::Column, |el| el.w_full())
                            .justify_between()
                            .when(!c.layout.hide_label, |el| el.child(label))
                            .child(s.toggle(*on))
                            .into_any_element(),
                        Kind::Row(detail) => row
                            .h(s.dp(c.layout.height.unwrap_or(tokens::HEIGHT[3])))
                            .w_full()
                            .justify_between()
                            .child(label)
                            .child(
                                div()
                                    .text_color(rgb(p.muted))
                                    .truncate()
                                    .child(detail.clone()),
                            )
                            .into_any_element(),
                        Kind::Section { expanded, .. } => row
                            .w_full()
                            .justify_between()
                            .child(label)
                            .child(if *expanded { "⌄" } else { "›" })
                            .into_any_element(),
                        Kind::Toast(tone) => {
                            let (fg, bg) = s.colors(*tone);
                            s.animate(
                                id,
                                row.bg(bg)
                                    .text_color(fg)
                                    .shadow_md()
                                    .child(label)
                                    .child("×"),
                            )
                        }
                        Kind::Playback {
                            playing,
                            position_ms,
                            duration_ms,
                        } => playback(
                            row,
                            s,
                            label,
                            (*playing, *position_ms, *duration_ms),
                            (id, enabled),
                            cx,
                        ),
                        _ => row.child(label).into_any_element(),
                    }
                }
            };
            let mut layout = c.layout;
            if matches!(c.kind, Kind::CalendarDay { .. }) {
                layout.background = None;
            }
            if focused {
                layout.show_on_hover = None;
            }
            let hint =
                tooltip.filter(|_| !c.kind.interactive() && !matches!(c.kind, Kind::Group(..)));
            let control = if (layout == Layout::default() && hint.is_none())
                || matches!(c.kind, Kind::Group(..) | Kind::ActionGroup(..))
            {
                control
            } else {
                s.frame(id, Axis::Column, layout)
                    .when(layout.hover_input && enabled, |el| {
                        el.on_hover(cx.listener(move |this, over: &bool, window, cx| {
                            this.send(Input::Hover(id, *over), window, cx)
                        }))
                    })
                    .when_some(hint, |el, t| s.hint(el, t))
                    .child(control)
                    .into_any_element()
            };
            let control = if let Some(scroll) = self.scrolls.get(&id) {
                scroll::Viewport::new(
                    id,
                    control,
                    scroll.clone(),
                    s,
                    self.ui.scene.typography.scrollbar_visibility,
                    enabled,
                    cx,
                )
                .into_any_element()
            } else {
                control
            };
            let control = match layout.motion {
                Some(cue) => s.transition(id, cue, control),
                None => control,
            };
            let control = self.track(Some(id), control);
            #[cfg(target_os = "macos")]
            let control = self.accessibility.measure(id, control);
            if axis == Axis::Stack {
                out = out.child(div().absolute().inset_0().flex().flex_col().child(control));
            } else {
                out = out.child(control);
            }
            if let Kind::Section {
                expanded: true,
                children,
            } = &c.kind
            {
                out = out.child(
                    div()
                        .pl(s.dp(tokens::SPACE[3]))
                        .w_full()
                        .child(self.stack(children, enabled, s, window, cx)),
                );
            }
        }
        out
    }
}

fn playback(
    row: Stateful<Div>,
    s: &Style,
    label: String,
    (playing, position, duration): (bool, u64, u64),
    (id, enabled): (Id, bool),
    cx: &mut Context<Surface>,
) -> AnyElement {
    let time = |ms: u64| format!("{}:{:02}", ms / 60000, (ms / 1000) % 60);
    let elapsed = position.min(duration) as f32 / duration.max(1) as f32;
    row.w_full()
        .h(s.dp(tokens::HEIGHT[3]))
        .child(if playing { "Ⅱ" } else { "▶" })
        .child(label)
        .child(progress(id, s, elapsed, enabled, cx))
        .child(format!("{} / {}", time(position), time(duration)))
        .into_any_element()
}

fn progress(
    id: Id,
    s: &Style,
    ratio: f32,
    enabled: bool,
    cx: &mut Context<Surface>,
) -> Stateful<Div> {
    // Measure the actual track. Label and duration remain playback controls.
    let rect = Rc::new(crate::std::cell::Cell::new(None));
    let read = rect.clone();
    div()
        .id(("seek", id))
        .relative()
        .flex_1()
        .h(s.dp(24.))
        .flex()
        .items_center()
        .child(
            canvas(move |bounds, _, _| rect.set(Some(bounds)), |_, _, _, _| ())
                .absolute()
                .inset_0(),
        )
        .child(
            div()
                .w_full()
                .h(s.dp(4.))
                .rounded(s.dp(4.))
                .bg(rgb(s.p.line))
                .child(
                    div()
                        .h_full()
                        .w(relative(ratio.clamp(0., 1.)))
                        .rounded(s.dp(4.))
                        .bg(rgb(s.p.accent)),
                ),
        )
        .when(enabled, |el| {
            el.cursor_pointer().on_click(cx.listener(
                move |this, event: &gpui::ClickEvent, window, cx| {
                    cx.stop_propagation();
                    if let Some(bounds) = read.get()
                        && let Some(point) = event.mouse_position()
                        && bounds.size.width > px(0.)
                    {
                        this.send(
                            Input::SeekFraction(
                                id,
                                (point.x - bounds.origin.x) / bounds.size.width,
                            ),
                            window,
                            cx,
                        );
                    }
                },
            ))
        })
}
