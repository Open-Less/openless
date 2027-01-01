use crate::access::Toggle;
use crate::{shell::Workspace, ui::Field, widgets::*};
use gpui::{prelude::*, *};
use openless_core::settings::edits::NumberSetting;
use serde::Serialize;
use serde_json::Value;

#[derive(IntoElement)]
struct HelpTrigger {
    id: SharedString,
    name: SharedString,
    desc: SharedString,
    p: Palette,
}

impl RenderOnce for HelpTrigger {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = crate::hover::focus_handle(window, cx, self.id.clone());
        let focused = focus.is_focused(window);
        let p = self.p;
        row()
            .id(self.id)
            .named(self.name)
            .size(dp(20.))
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .flex_shrink_0()
            .hover(move |s| s.bg(p.hover))
            .active(move |s| s.bg(p.pressed_bg()))
            .when(focused, |d| d.bg(p.hover).border_1().border_color(p.blue))
            .child(icon("help", 13., if focused { p.ink } else { p.muted }))
            .hover_help("settings-help", self.desc, focus)
    }
}

impl Workspace {
    pub fn group_card(&self, title: &str) -> Div {
        self.p
            .card()
            .hover_group("settings-help")
            .flex_shrink_0()
            .when(!title.is_empty(), |d| {
                d.child(
                    paragraph(self.t(title), 13., self.p.ink)
                        .font_family(self.p.fonts.title)
                        .font_weight(FontWeight::SEMIBOLD)
                        .pb(dp(8.)),
                )
            })
    }
    pub fn setting(&self, name: &str, description: &str, control: impl IntoElement) -> Div {
        self.setting_label(
            self.t(name),
            if description.is_empty() {
                SharedString::default()
            } else {
                self.t(description)
            },
            control,
        )
    }
    pub fn setting_label(
        &self,
        name: impl Into<SharedString>,
        description: impl Into<SharedString>,
        control: impl IntoElement,
    ) -> Div {
        self.setting_row(
            name.into(),
            description.into(),
            control,
            self.prefs.stacked_row_layout || self.size.width < 830.,
        )
    }

    pub(super) fn setting_row(
        &self,
        name: SharedString,
        desc: SharedString,
        control: impl IntoElement,
        stacked: bool,
    ) -> Div {
        let p = self.p;

        let heading = row()
            .gap(dp(6.))
            .when_else(stacked, |d| d.w_full(), |d| d.flex_1())
            .child(
                label(name.clone(), 14., p.text)
                    .min_w_0()
                    .whitespace_normal()
                    .flex_shrink(),
            )
            .when(!desc.is_empty(), |d| {
                d.child(HelpTrigger {
                    id: SharedString::from(format!("hint-{name}")),
                    name: name.clone(),
                    desc,
                    p,
                })
            });
        div()
            .flex()
            .min_w_0()
            .min_h(dp(49.))
            .py(dp(8.))
            .gap(dp(if stacked { 6. } else { 16. }))
            .flex_shrink_0()
            .when_else(
                stacked,
                |d| d.flex_col().items_start(),
                |d| d.flex_row().items_center().justify_between(),
            )
            .child(heading)
            .child(
                row()
                    .min_w_0()
                    .when_else(stacked, |d| d.w_full(), |d| d.max_w(relative(0.67)))
                    .child(control),
            )
    }
    pub fn switch_control(
        &self,
        id: impl Into<ElementId>,
        name: SharedString,
        checked: bool,
        cx: &Context<Self>,
        change: impl Fn(&mut Self, bool, &mut Window, &mut Context<Self>) + 'static,
    ) -> Toggle {
        Toggle {
            id: id.into(),
            name,
            checked,
            disabled: false,
            change: std::rc::Rc::new(
                cx.listener(move |s, value: &bool, w, cx| change(s, *value, w, cx)),
            ),
        }
    }
    pub fn switch_row(
        &self,
        key: &'static str,
        name: &str,
        description: &str,
        checked: bool,
        cx: &Context<Self>,
    ) -> Div {
        self.setting(
            name,
            description,
            self.switch_control(key, self.t(name), checked, cx, move |s, value, _, cx| {
                s.edit(key, value, cx)
            }),
        )
    }
    pub fn pick_value<T: Serialize>(
        &self,
        key: &'static str,
        current: T,
        items: &'static [(&'static str, &'static str)],
        cx: &Context<Self>,
    ) -> AnyElement {
        let current = serde_json::to_value(current).unwrap_or_default();
        let entries: Vec<_> = items
            .iter()
            .map(|(value, title)| (self.t(title), current == *value))
            .collect();
        let selected = entries
            .iter()
            .find(|(_, selected)| *selected)
            .map(|e| e.0.clone())
            .unwrap_or_else(|| "—".into());
        self.dropdown(
            crate::ui::Dropdown::new(key, selected, entries),
            cx.weak_entity(),
            move |s, index, _, cx| s.edit(key, items[index].0, cx),
        )
    }
    pub fn option_row<T: Serialize>(
        &self,
        key: &'static str,
        name: &str,
        description: &str,
        current: T,
        items: &'static [(&'static str, &'static str)],
        cx: &Context<Self>,
    ) -> Div {
        self.setting(name, description, self.pick_value(key, current, items, cx))
    }
    pub fn select_number(
        &self,
        key: &'static str,
        selected: impl Into<Value>,
        values: Vec<(Value, SharedString)>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let selected = selected.into();
        let title = values
            .iter()
            .find(|(v, _)| *v == selected)
            .map(|(_, t)| t.clone())
            .unwrap_or_else(|| selected.to_string().into());
        let options = values
            .iter()
            .map(|(value, t)| (t.clone(), *value == selected))
            .collect();
        self.dropdown(
            crate::ui::Dropdown::new(key, title, options),
            cx.weak_entity(),
            move |s, index, _, cx| s.edit(key, values[index].0.clone(), cx),
        )
    }
    pub fn string_row(
        &self,
        key: &'static str,
        name: &'static str,
        description: &'static str,
        value: &str,
        lines: usize,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.p;
        let text = value.to_owned();
        let preview: String = text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(32)
            .collect();
        self.setting(
            name,
            description,
            p.control(key)
                .px(dp(10.))
                .h(dp(32.))
                .bg(p.bg)
                .when(!preview.is_empty(), |d| {
                    d.child(
                        label(
                            if value.chars().count() > 32 {
                                format!("{preview}…")
                            } else {
                                preview
                            },
                            13.,
                            p.text,
                        )
                        .overflow_hidden(),
                    )
                })
                .child(icon("pencil", 14., p.secondary))
                .on_press(self.click(cx, move |s, w, cx| {
                    s.dialog(
                        crate::ui::DialogSpec::new(
                            s.t(name),
                            if description.is_empty() {
                                SharedString::default()
                            } else {
                                s.t(description)
                            },
                            s.t("channelEditor.save"),
                        )
                        .fields(vec![Field::new(s.t(name), text.clone()).lines(lines)]),
                        w,
                        cx,
                        move |s, v, _, cx| {
                            s.confirmed(cx);
                            s.edit(key, v[0].trim(), cx);
                        },
                    );
                })),
        )
    }
}

impl Workspace {
    pub fn number_row(
        &self,
        field: NumberSetting,
        name: &str,
        description: &str,
        cx: &Context<Self>,
    ) -> Div {
        let key = field.key();
        let value = field.current(&self.prefs);
        let bounds = field.bounds();
        let min = *bounds.start();
        let max = *bounds.end();
        let title = self.t(name);
        let range = format!("{min}\u{00A0}–\u{00A0}{max}");
        self.setting(
            name,
            description,
            self.p
                .tabular(self.p.button(key, value.to_string()))
                .on_press(self.click(cx, move |s, w, cx| {
                    let range = range.clone();
                    s.dialog(
                        crate::ui::DialogSpec::new(
                            title.clone(),
                            range.clone(),
                            s.t("channelEditor.save"),
                        )
                        .fields(vec![Field::new(title.clone(), value.to_string())]),
                        w,
                        cx,
                        move |s, v, _, cx| {
                            let err = s.lang.fmt(
                                "desktop.numberRangeError",
                                &[("min", min.to_string()), ("max", max.to_string())],
                            );
                            let Some(n) = field.parse(&v[0]) else {
                                return s.problem(err, cx);
                            };
                            s.confirmed(cx);
                            s.edit(key, n, cx);
                        },
                    )
                })),
        )
    }
}
