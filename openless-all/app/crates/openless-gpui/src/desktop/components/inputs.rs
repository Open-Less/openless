use super::*;

#[derive(IntoElement)]
pub(in crate::desktop) struct OlTextField {
    state: Entity<InputState>,
    colors: Palette,
    scale: f32,
    height: Option<f32>,
    radius: f32,
    prefix_icon: Option<&'static str>,
    cleanable: bool,
    mask_toggle: bool,
    invalid: bool,
    multiline: bool,
    mono: bool,
    text_size_override: Option<f32>,
    bg_override: Option<Hsla>,
}

impl OlTextField {
    pub fn new(state: &Entity<InputState>, colors: Palette, scale: f32) -> Self {
        Self {
            state: state.clone(),
            colors,
            scale,
            height: None,
            radius: RADIUS_CONTROL,
            prefix_icon: None,
            cleanable: false,
            mask_toggle: false,
            invalid: false,
            multiline: false,
            mono: false,
            text_size_override: None,
            bg_override: None,
        }
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    pub fn prefix_icon(mut self, icon: &'static str) -> Self {
        self.prefix_icon = Some(icon);
        self
    }

    pub fn cleanable(mut self, cleanable: bool) -> Self {
        self.cleanable = cleanable;
        self
    }

    pub fn mask_toggle(mut self) -> Self {
        self.mask_toggle = true;
        self
    }

    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    pub fn multiline(mut self, height: f32) -> Self {
        self.multiline = true;
        self.height = Some(height);
        self
    }

    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    pub fn text_size(mut self, size: f32) -> Self {
        self.text_size_override = Some(size);
        self
    }

    pub fn bg_color(mut self, color: Hsla) -> Self {
        self.bg_override = Some(color);
        self
    }
}

impl RenderOnce for OlTextField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focused = self.state.read(cx).focus_handle(cx).is_focused(window);
        let s = self.scale;
        let bg = self.bg_override.unwrap_or(self.colors.field_bg);
        let border_color = if self.invalid {
            self.colors.err
        } else if focused {
            self.colors.blue
        } else {
            gpui::transparent_black()
        };

        let mut input = Input::new(&self.state)
            .appearance(false)
            .cleanable(self.cleanable)
            .w_full()
            .p_0()
            .text_size(px(self.text_size_override.unwrap_or(15.) * s))
            .text_color(self.colors.ink)
            .when(self.mono, |i| i.font_family("monospace"));
        if self.mask_toggle {
            input = input.mask_toggle();
        }
        if self.multiline {
            let h = self.height.unwrap_or(112.0);
            input = input.h(px((h - 16.0).max(48.0) * s));
            return div()
                .w_full()
                .min_w_0()
                .flex()
                .items_start()
                .px(px(12. * s))
                .py(px(8. * s))
                .min_h(px(h * s))
                .rounded(px(self.radius * s))
                .bg(bg)
                .border_1()
                .border_color(border_color)
                .child(div().flex_1().min_w_0().w_full().child(input));
        }

        let h = self.height.unwrap_or(38.0);
        div()
            .w_full()
            .min_w_0()
            .h(px(h * s))
            .flex()
            .items_center()
            .gap(px(8. * s))
            .px(px(12. * s))
            .rounded(px(self.radius * s))
            .bg(bg)
            .border_1()
            .border_color(border_color)
            .when_some(self.prefix_icon, |row, icon| {
                row.child(
                    crate::assets::icon(icon)
                        .size(px(14. * s))
                        .text_color(self.colors.ink_3)
                        .flex_shrink_0(),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .w_full()
                    .h_full()
                    .flex()
                    .items_center()
                    .child(input),
            )
    }
}


impl Desktop {
    pub(in crate::desktop) fn text_field(&self, state: &Entity<InputState>) -> OlTextField {
        OlTextField::new(state, self.colors, self.scale())
    }

    /// 1:1 translation of `.ol-field` search input with leading magnifying glass & clear button.
    pub(in crate::desktop) fn search_field(&self, state: &Entity<InputState>) -> OlTextField {
        OlTextField::new(state, self.colors, self.scale())
            .prefix_icon("search")
            .cleanable(true)
    }

    /// 1:1 translation of `ExpandingSearch` (`36x36` circular button expanding to `220px` soft pill).
    pub(in crate::desktop) fn expanding_search(
        &self,
        id: &'static str,
        state: &Entity<InputState>,
        open: bool,
        cx: &gpui::Context<Self>,
    ) -> Div {
        let s = self.scale();
        let c = self.colors;
        let has_value = !state.read(cx).value().trim().is_empty();
        if open || has_value {
            let input_entity = state.clone();
            div()
                .w(px(220. * s))
                .flex_shrink_0()
                .child(
                    OlTextField::new(&input_entity, c, s)
                        .height(36.0)
                        .radius(18.0)
                        .prefix_icon("search")
                        .cleanable(true),
                )
        } else {
            let input_entity = state.clone();
            div().flex_shrink_0().child(
                div()
                    .id(id)
                    .tab_index(0)
                    .size(px(36. * s))
                    .rounded_full()
                    .bg(c.field_bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_color(c.ink_2)
                    .hover(move |st| st.bg(c.choice_active_bg).text_color(c.ink))
                    .child(crate::assets::icon("search").size(px(15. * s)))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.search_open = true;
                        input_entity.update(cx, |field, cx| field.focus(window, cx));
                        cx.notify();
                    })),
            )
        }
    }

}
