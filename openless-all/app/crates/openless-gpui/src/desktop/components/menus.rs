use super::*;

struct SelectTrigger {
    id: ElementId,
    label: SharedString,
    scale: f32,
    colors: Palette,
    bg: Option<Hsla>,
    min_w: f32,
    disabled: bool,
    selected: bool,
}

impl Selectable for SelectTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl RenderOnce for SelectTrigger {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let s = self.scale;
        let bg = self.bg.unwrap_or(self.colors.field_bg);
        let colors = self.colors;
        div()
            .id(self.id)
            .tab_index(0)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8. * s))
            .h(px(34. * s))
            .min_w(px(self.min_w * s))
            .w_full()
            .px(px(12. * s))
            .rounded(px(RADIUS_CONTROL * s))
            .bg(bg)
            .border_1()
            .border_color(if self.selected {
                colors.blue
            } else {
                gpui::transparent_black()
            })
            .text_size(px(14. * s))
            .text_color(colors.ink)
            .when(self.disabled, |d| d.opacity(0.5))
            .when(!self.disabled, |d| {
                d.cursor_pointer()
                    .hover(move |st| st.bg(colors.choice_active_bg))
                    .focus(move |st| st.border_color(colors.blue))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(self.label),
            )
            .child(
                crate::assets::icon("chevDown")
                    .size(px(11. * s))
                    .text_color(colors.ink_3)
                    .flex_shrink_0(),
            )
    }
}

#[derive(IntoElement)]
struct ActionMenuTrigger {
    id: ElementId,
    icon: &'static str,
    scale: f32,
    colors: Palette,
    size: f32,
    selected: bool,
}

impl Selectable for ActionMenuTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl RenderOnce for ActionMenuTrigger {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let s = self.scale;
        let colors = self.colors;
        div()
            .id(self.id)
            .tab_index(0)
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .size(px(self.size * s))
            .rounded_full()
            .cursor_pointer()
            .bg(if self.selected {
                colors.sidebar_active
            } else {
                colors.surface_2
            })
            .text_color(colors.ink_2)
            .hover(move |st| st.bg(colors.choice_active_bg).text_color(colors.ink))
            .active(move |st| st.bg(colors.sidebar_active))
            .child(crate::assets::icon(self.icon).size(px(16. * s)))
    }
}

impl Desktop {
    pub(in crate::desktop) fn ol_select(
        &self,
        id: impl Into<ElementId>,
        current_label: impl Into<SharedString>,
        selected_value: String,
        options: Vec<SelectOption>,
        anchor: Corner,
        bg: Option<Hsla>,
        min_w: f32,
        cx: &gpui::Context<Self>,
        on_select: impl Fn(&mut Self, String, &mut Window, &mut gpui::Context<Self>) + 'static,
    ) -> AnyElement {
        let id: ElementId = id.into();
        let trigger_id = ElementId::Name(SharedString::from(format!("sel-trg:{id:?}")));
        let popover_id = ElementId::Name(SharedString::from(format!("sel-pop:{id:?}")));
        let list_id = ElementId::Name(SharedString::from(format!("sel-list:{id:?}")));
        let s = self.scale();
        let c = self.colors;
        let desktop = cx.weak_entity();
        let on_select = Rc::new(on_select);
        let empty_text = self.t("emptyStates.noOptionsAvailable");
        let disabled = options.is_empty();

        let trigger = SelectTrigger {
            id: trigger_id,
            label: current_label.into(),
            scale: s,
            colors: c,
            bg,
            min_w,
            disabled,
            selected: false,
        };
        if disabled {
            return trigger.into_any_element();
        }

        Popover::new(popover_id)
            .appearance(false)
            .overlay_closable(true)
            .anchor(anchor)
            .trigger(trigger)
            .content(move |_, _window, pop_cx| {
                let pop = pop_cx.entity();
                let mut list = div()
                    .id(list_id.clone())
                    .max_h(px(280. * s))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(2. * s));
                if options.is_empty() {
                    list = list.child(
                        div()
                            .px(px(10. * s))
                            .py(px(16. * s))
                            .text_size(px(13. * s))
                            .text_color(c.ink_4)
                            .text_center()
                            .child(empty_text.clone()),
                    );
                } else {
                    for (idx, opt) in options.iter().enumerate() {
                        let is_selected = opt.value == selected_value;
                        let val = opt.value.clone();
                        let desktop = desktop.clone();
                        let pop = pop.clone();
                        let on_select = on_select.clone();
                        let mut item = div()
                            .id(("sel-item", idx))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8. * s))
                            .px(px(12. * s))
                            .py(px(8. * s))
                            .rounded(px(RADIUS_CONTROL * s))
                            .text_size(px(14. * s))
                            .text_color(if is_selected {
                                c.choice_active_ink
                            } else {
                                c.ink
                            })
                            .font_weight(if is_selected {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .when(opt.disabled, |el| el.opacity(0.45))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(opt.label.clone()),
                            );
                        if is_selected {
                            item = item.child(
                                crate::assets::icon("check")
                                    .size(px(12. * s))
                                    .text_color(c.blue)
                                    .flex_shrink_0(),
                            );
                        }
                        if !opt.disabled {
                            item = item
                                .cursor_pointer()
                                .hover(move |st| st.bg(c.choice_hover_bg))
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    pop.update(cx, |state, cx| state.dismiss(window, cx));
                                    let _ = desktop.update(cx, |view, cx| {
                                        on_select(view, val.clone(), window, cx);
                                    });
                                    window.refresh();
                                });
                        }
                        list = list.child(item);
                    }
                }
                div()
                    .w(px(min_w.max(180.) * s))
                    .max_w(px(360. * s))
                    .p(px(4. * s))
                    .rounded(px(RADIUS_PANEL * s))
                    .bg(c.select_popover_bg)
                    .border_1()
                    .border_color(c.select_popover_border)
                    .shadow(c.shadow_popover())
                    .child(list)
                    .with_animation(
                        "select-pop-in",
                        Animation::new(std::time::Duration::from_millis(180))
                            .with_easing(gpui::ease_out_quint()),
                        move |el, t| {
                            el.opacity(0.25 + 0.75 * t)
                                .relative()
                                .top(px((1.0 - t) * -4.0 * s))
                        },
                    )
            })
            .into_any_element()
    }

    /// 1:1 translation of React `ActionMenu` (`36x36` circular `...` trigger + popover menu).
    pub(in crate::desktop) fn ol_action_menu(
        &self,
        id: impl Into<ElementId>,
        icon: &'static str,
        size: f32,
        anchor: Corner,
        items: Vec<ActionMenuItem>,
        cx: &gpui::Context<Self>,
    ) -> AnyElement {
        let id: ElementId = id.into();
        let trigger_id = ElementId::Name(SharedString::from(format!("menu-trg:{id:?}")));
        let popover_id = ElementId::Name(SharedString::from(format!("menu-pop:{id:?}")));
        let s = self.scale();
        let c = self.colors;
        let desktop = cx.weak_entity();
        let items = Rc::new(items);

        let trigger = ActionMenuTrigger {
            id: trigger_id,
            icon,
            scale: s,
            colors: c,
            size,
            selected: false,
        };

        Popover::new(popover_id)
            .appearance(false)
            .overlay_closable(true)
            .anchor(anchor)
            .trigger(trigger)
            .content(move |_, _window, pop_cx| {
                let pop = pop_cx.entity();
                let mut col = div()
                    .min_w(px(168. * s))
                    .max_w(px(280. * s))
                    .p(px(4. * s))
                    .rounded(px(RADIUS_PANEL * s))
                    .bg(c.select_popover_bg)
                    .border_1()
                    .border_color(c.select_popover_border)
                    .shadow(c.shadow_popover())
                    .flex()
                    .flex_col()
                    .gap(px(2. * s));
                for (idx, item) in items.iter().enumerate() {
                    if item.divider_before {
                        col = col.child(
                            div()
                                .h(px(1.))
                                .mx(px(6. * s))
                                .my(px(4. * s))
                                .bg(c.line_soft),
                        );
                    }
                    let ink = if item.danger { c.err } else { c.ink };
                    let desktop = desktop.clone();
                    let pop = pop.clone();
                    let action = item.action.clone();
                    let mut row = div()
                        .id(("menu-item", idx))
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(9. * s))
                        .px(px(10. * s))
                        .py(px(7. * s))
                        .rounded(px(RADIUS_CONTROL * s))
                        .text_size(px(14. * s))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink)
                        .when(item.disabled, |el| el.opacity(0.45))
                        .when_some(item.icon, |el, ic| {
                            el.child(
                                crate::assets::icon(ic)
                                    .size(px(14. * s))
                                    .text_color(if item.danger { c.err } else { c.ink_2 })
                                    .flex_shrink_0(),
                            )
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(item.label.clone()),
                                )
                                .when_some(item.detail.clone(), |el, detail| {
                                    el.child(
                                        div()
                                            .mt(px(2. * s))
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_size(px(11.5 * s))
                                            .text_color(c.ink_4)
                                            .child(detail),
                                    )
                                }),
                        );
                    if !item.disabled {
                        row = row
                            .cursor_pointer()
                            .hover(move |st| st.bg(c.choice_hover_bg))
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                pop.update(cx, |state, cx| state.dismiss(window, cx));
                                let _ = desktop.update(cx, |view, cx| action(view, window, cx));
                                window.refresh();
                            });
                    }
                    col = col.child(row);
                }
                col.with_animation(
                    "menu-pop-in",
                    Animation::new(std::time::Duration::from_millis(180))
                        .with_easing(gpui::ease_out_quint()),
                    move |el, t| {
                        el.opacity(0.25 + 0.75 * t)
                            .relative()
                            .top(px((1.0 - t) * -4.0 * s))
                    },
                )
            })
            .into_any_element()
    }

}
