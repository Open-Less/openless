use super::*;

impl Desktop {
    pub(in crate::desktop) fn empty_state_card(
        &self,
        icon: &'static str,
        kind: EmptyStateKind,
        title: impl Into<SharedString>,
        desc: Option<SharedString>,
        action: Option<AnyElement>,
    ) -> Div {
        let s = self.scale();
        let c = self.colors;
        let (card_bg, card_bd, tile_bg, tile_bd, icon_color) = match kind {
            EmptyStateKind::Normal => (
                c.surface_2,
                c.line,
                c.blue_soft,
                c.pill_blue_border,
                c.blue,
            ),
            EmptyStateKind::Neutral => (c.surface_2, c.line, c.surface, c.line, c.ink_3),
            EmptyStateKind::Failed => (
                c.err.opacity(0.06),
                c.err.opacity(0.28),
                c.err.opacity(0.12),
                c.err.opacity(0.28),
                c.err,
            ),
        };
        div()
            .w_full()
            .min_w_0()
            .min_h(px(58. * s))
            .px(px(14. * s))
            .py(px(12. * s))
            .rounded(px(RADIUS_PANEL * s))
            .bg(card_bg)
            .border_1()
            .border_color(card_bd)
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(12. * s))
            .child(
                div()
                    .size(px(38. * s))
                    .rounded(px(RADIUS_CONTROL * s))
                    .bg(tile_bg)
                    .border_1()
                    .border_color(tile_bd)
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .child(
                        crate::assets::icon(icon)
                            .size(px(20. * s))
                            .text_color(icon_color),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(140. * s))
                    .flex()
                    .flex_col()
                    .gap(px(2. * s))
                    .child(
                        div()
                            .text_size(px(15. * s))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(c.ink)
                            .child(title.into()),
                    )
                    .when_some(desc, |col, d| {
                        col.child(
                            div()
                                .text_size(px(13.5 * s))
                                .text_color(c.ink_3)
                                .child(d),
                        )
                    }),
            )
            .when_some(action, |row, act| {
                row.child(div().flex().items_center().gap(px(6. * s)).child(act))
            })
    }

    /// 1:1 translation of `EmptyState(size="page")` (`empty-state.css:73-116`).
    pub(in crate::desktop) fn empty_state_page(
        &self,
        icon: &'static str,
        kind: EmptyStateKind,
        title: impl Into<SharedString>,
        desc: Option<SharedString>,
        action: Option<AnyElement>,
    ) -> Div {
        let s = self.scale();
        let c = self.colors;
        let (tile_bg, tile_bd, icon_color) = match kind {
            EmptyStateKind::Normal => (c.blue_soft, c.pill_blue_border, c.blue),
            EmptyStateKind::Neutral => (c.surface_2, c.line, c.ink_3),
            EmptyStateKind::Failed => (c.err.opacity(0.10), c.err.opacity(0.28), c.err),
        };
        div()
            .w_full()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(px(24. * s))
            .py(px(40. * s))
            .gap(px(10. * s))
            .child(
                div()
                    .size(px(52. * s))
                    .mb(px(4. * s))
                    .rounded(px(16. * s))
                    .bg(tile_bg)
                    .border_1()
                    .border_color(tile_bd)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        crate::assets::icon(icon)
                            .size(px(24. * s))
                            .text_color(icon_color),
                    ),
            )
            .child(
                div()
                    .max_w(px(360. * s))
                    .text_center()
                    .text_size(px(16. * s))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c.ink)
                    .child(title.into()),
            )
            .when_some(desc, |col, d| {
                col.child(
                    div()
                        .max_w(px(360. * s))
                        .text_center()
                        .text_size(px(14. * s))
                        .text_color(c.ink_3)
                        .child(d),
                )
            })
            .when_some(action, |col, act| {
                col.child(
                    div()
                        .mt(px(6. * s))
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(8. * s))
                        .child(act),
                )
            })
    }

    /// 1:1 translation of `EmptyState(size="row")` (`empty-state.css:190-235`).
    pub(in crate::desktop) fn empty_state_row(
        &self,
        kind: EmptyStateKind,
        title: impl Into<SharedString>,
        action: Option<AnyElement>,
    ) -> Div {
        let s = self.scale();
        let c = self.colors;
        let failed = kind == EmptyStateKind::Failed;
        div()
            .w_full()
            .min_h(px(36. * s))
            .px(px(12. * s))
            .py(px(8. * s))
            .rounded(px(RADIUS_CONTROL * s))
            .border_1()
            .when(!failed, |d| d.border_dashed().border_color(c.line))
            .when(failed, |d| {
                d.border_color(c.err.opacity(0.30)).bg(c.err.opacity(0.05))
            })
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(10. * s))
            .child(
                div()
                    .flex_1()
                    .min_w(px(140. * s))
                    .text_size(px(14. * s))
                    .text_color(if failed { c.ink_2 } else { c.ink_3 })
                    .child(title.into()),
            )
            .when_some(action, |row, act| row.child(act))
    }

    /// 1:1 translation of `.ol-section-title` (`refinements.css:113-128`).
    pub(in crate::desktop) fn section_title(&self, title: impl Into<SharedString>) -> Div {
        let s = self.scale();
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(6. * s))
            .pb(px(10. * s))
            .mb(px(4. * s))
            .border_b_1()
            .border_color(self.colors.line)
            .text_size(px(14.5 * s))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(self.colors.ink_2)
            .child(title.into())
    }

    /// 1:1 translation of 2-column `.ol-setting-row` (`setting-row.css`).
    pub(in crate::desktop) fn setting_row_2col(
        &self,
        label: impl Into<SharedString>,
        desc: Option<SharedString>,
        first: bool,
        control: impl IntoElement,
    ) -> Div {
        let s = self.scale();
        let c = self.colors;
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(16. * s))
            .py(px(16. * s))
            .when(!first, |row| {
                row.border_t_1().border_color(c.line_soft)
            })
            .child(
                div()
                    .w(px(236. * s))
                    .flex_shrink_0()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(15.5 * s))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(c.ink)
                            .child(label.into()),
                    )
                    .when_some(desc, |col, d| {
                        col.child(
                            div()
                                .mt(px(4. * s))
                                .text_size(px(13. * s))
                                .text_color(c.ink_4)
                                .child(d),
                        )
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_start()
                    .child(control),
            )
    }

    /// Inset white/surface frame inside `28px` raised cards (History, Style Packs, Usage).
    pub(in crate::desktop) fn inset_frame(&self) -> Div {
        let s = self.scale();
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .rounded(px(RADIUS_PANEL * s))
            .bg(self.colors.surface)
    }

    /// Monospace keycap badge (`Kbd.tsx`).
    pub(in crate::desktop) fn kbd_badge(&self, text: impl Into<SharedString>) -> Div {
        let s = self.scale();
        let c = self.colors;
        div()
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .px(px(8. * s))
            .py(px(3. * s))
            .min_h(px(24. * s))
            .rounded(px(7. * s))
            .bg(c.surface_2)
            .border_1()
            .border_color(c.line_strong)
            .text_size(px(13. * s))
            .font_weight(FontWeight::MEDIUM)
            .text_color(c.ink)
            .child(text.into())
    }

    /// 1:1 translation of `PageHeader.tsx`.
    pub(in crate::desktop) fn page_header_view(
        &self,
        spec: PageHeaderSpec,
        right: Option<AnyElement>,
    ) -> Div {
        let s = self.scale();
        let c = self.colors;
        div()
            .w_full()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(24. * s))
            .flex_shrink_0()
            .mb(px(if spec.compact { 2. } else { 8. } * s))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .when_some(spec.kicker, |col, kicker| {
                        col.child(
                            div()
                                .text_size(px(12. * s))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(c.ink_4)
                                .mb(px(6. * s))
                                .child(kicker.to_uppercase()),
                        )
                    })
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(28. * s))
                            .line_height(px(35. * s))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c.ink)
                            .when_some(self.font_family("title"), |t, f| t.font_family(f))
                            .child(spec.title),
                    )
                    .when_some(spec.desc, |col, desc| {
                        col.child(
                            div()
                                .mt(px(6. * s))
                                .max_w(px(640. * s))
                                .text_size(px(14.5 * s))
                                .text_color(c.ink_3)
                                .child(desc),
                        )
                    }),
            )
            .when_some(right, |row, actions| {
                row.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8. * s))
                        .flex_shrink_0()
                        .child(actions),
                )
            })
    }

    /// 1:1 translation of `ToastPanel` (`toast.css`).
    pub(in crate::desktop) fn render_toast(
        &self,
        text: String,
        is_error: bool,
        cx: &gpui::Context<Self>,
    ) -> Div {
        let s = self.scale();
        let c = self.colors;
        let is_success = !is_error
            && (text == self.t("common.copied")
                || text == self.t("common.saved")
                || text == self.t("common.apiKeySaved")
                || text == self.t("style.pack.saveSuccess")
                || text.contains("Saved")
                || text.contains("已保存")
                || text.contains("已复制"));
        let badge_bg: Hsla = if is_error {
            if c.is_dark {
                gpui::rgb(0xff453a).into()
            } else {
                gpui::rgb(0xff3b30).into()
            }
        } else if is_success {
            if c.is_dark {
                gpui::rgb(0x30d158).into()
            } else {
                gpui::rgb(0x34c759).into()
            }
        } else if c.is_dark {
            gpui::rgb(0x0a84ff).into()
        } else {
            gpui::rgb(0x007aff).into()
        };
        let badge_icon = if is_error {
            "close"
        } else if is_success {
            "check"
        } else {
            "info"
        };

        let formatted = if is_error {
            crate::app_service::format_error_notice(&text, &self.catalog)
        } else {
            crate::app_service::FormattedNotice {
                title: text.clone(),
                description: None,
            }
        };

        let toast_anim_id = ElementId::Name(SharedString::from(format!("toast:{}", self.toast_seq)));
        let top_base = if cfg!(target_os = "macos") { 36. } else { 14. };
        div()
            .absolute()
            .top(px(top_base * s))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                div()
                    .w(px(356. * s))
                    .max_w(gpui::relative(0.88))
                    .p(px(12. * s))
                    .rounded(px(24. * s))
                    .bg(c.toast_bg)
                    .border_1()
                    .border_color(c.toast_line)
                    .shadow(c.shadow_toast())
                    .flex()
                    .items_center()
                    .gap(px(12. * s))
                    .child(
                        div()
                            .size(px(36. * s))
                            .rounded(px(12. * s))
                            .bg(badge_bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .child(
                                crate::assets::icon(badge_icon)
                                    .size(px(17. * s))
                                    .text_color(gpui::white()),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3. * s))
                            .child(
                                div()
                                    .text_size(px(14. * s))
                                    .line_height(px(20. * s))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(c.ink)
                                    .line_clamp(2)
                                    .child(formatted.title),
                            )
                            .when_some(formatted.description, |col, desc| {
                                col.child(
                                    div()
                                        .text_size(px(13. * s))
                                        .line_height(px(18. * s))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(c.ink_3)
                                        .line_clamp(3)
                                        .child(desc),
                                )
                            }),
                    )
                    .child(self.ol_icon_button(
                        "dismiss-notice",
                        "close",
                        String::new(),
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        cx,
                        |view, _, cx| {
                            view.notice = None;
                            view.notice_error = false;
                            view.notice_timer = None;
                            cx.notify();
                        },
                    ))
                    .with_animation(
                        toast_anim_id,
                        Animation::new(std::time::Duration::from_millis(240))
                            .with_easing(gpui::ease_out_quint()),
                        move |el, t| {
                            el.opacity(t)
                                .relative()
                                .top(px((1.0 - t) * -12.0 * s))
                        },
                    ),
            )
    }
}
