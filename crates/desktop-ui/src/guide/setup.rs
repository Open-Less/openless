use super::*;

#[derive(Clone, Copy)]
pub(super) enum Setup {
    Restore,
    Model(&'static str),
}

impl Workspace {
    pub(crate) fn setup_open(&self) -> bool {
        self.page == Page::Settings && self.guide.setup.is_some()
    }

    pub(super) fn open_setup(&mut self, setup: Setup, cx: &mut Context<Self>) {
        if self.page != Page::Guide || self.has_dialog() {
            return;
        }
        self.guide_name(cx);
        self.guide.error = None;
        self.guide.setup = Some(setup);
        match setup {
            Setup::Restore => self.open_settings("cloudServices", "", cx),
            Setup::Model(kind) => self.open_settings("services", kind, cx),
        }
        self.settings.focus_search = false;
        self.ui.refocus = true;
    }

    pub(crate) fn close_setup(&mut self, cx: &mut Context<Self>) {
        if let Some(Setup::Model(kind)) = self.guide.setup {
            if self.model_manager_open() {
                self.route_settings("services", kind, cx);
                return;
            }
            if self.channel_header().is_some() {
                self.before_channel_change(crate::settings::ChannelDestination::List, cx);
                return;
            }
        }
        self.go(Page::Guide, cx);
    }

    pub(crate) fn guide_with_setup(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let page = self.guide_page(w, cx);
        let Some(setup) = self.guide.setup.filter(|_| self.setup_open()) else {
            return page.children(self.guide.setup_overlay.fade_out(w));
        };
        let p = self.p;
        let (width, heading, body, model) = match setup {
            Setup::Restore => (
                680.,
                self.t("desktopGuide.restoreFromCloud"),
                self.cloud_page(w, cx),
                false,
            ),
            Setup::Model(kind) => {
                let heading = self
                    .channel_header()
                    .map(|(title, _)| title)
                    .unwrap_or_else(|| {
                        self.t(match kind {
                            "llm" => "desktopGuide.polishTitle",
                            "omni" => "desktopGuide.omniTitle",
                            _ => "desktopGuide.recognitionTitle",
                        })
                    });
                (820., heading, self.guide_service_content(w, cx), true)
            }
        };
        let editing = self.channel_header().is_some();
        let close = || self.click(cx, |s, _, cx| s.close_setup(cx));
        let panel = col()
            .id("guide-setup")
            .occlude()
            .rounded(radius::dialog())
            .bg(p.bg)
            .shadow_lg()
            .overflow_hidden()
            .gap(dp(16.))
            .w(dp(width))
            .h(dp(680.))
            .max_w(relative(0.95))
            .max_h(relative(0.94))
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                row()
                    .px(dp(24.))
                    .pt(dp(24.))
                    .pb(dp(12.))
                    .gap(dp(12.))
                    .border_b_1()
                    .border_color(p.hairline())
                    .flex_shrink_0()
                    .child(
                        col()
                            .gap(dp(4.))
                            .flex_1()
                            .child(
                                paragraph(heading, 20., p.ink)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .line_clamp(1)
                                    .text_ellipsis(),
                            )
                            .when(model, |d| {
                                d.child(paragraph(
                                    self.t("settings.channels.autoSaveHint"),
                                    13.,
                                    p.muted,
                                ))
                            }),
                    )
                    .child(
                        p.tool("close-setup", "x", self.t("common.close"))
                            .on_press(close()),
                    ),
            )
            .child(
                crate::ui::OverlayScroll::new(
                    if editing {
                        "setup-editor"
                    } else {
                        "setup-content"
                    },
                    p,
                    col().px(dp(20.)).pb(dp(16.)).child(body.flex_shrink_0()),
                )
                .flex_1(),
            )
            .when(model, |d| {
                let setup_docs_url = self.guide_setup_docs_url();
                d.child(
                    row()
                        .justify_between()
                        .flex_wrap()
                        .px(dp(24.))
                        .pt(dp(12.))
                        .pb(dp(24.))
                        .border_t_1()
                        .border_color(p.hairline())
                        .gap(dp(8.))
                        .flex_shrink_0()
                        .child(
                            row()
                                .gap(dp(12.))
                                .child(label(
                                    self.t(if self.saving() {
                                        "common.saving"
                                    } else {
                                        "modal.autoSaveHint"
                                    }),
                                    13.,
                                    p.muted,
                                ))
                                .child(self.guide_link_button(
                                    "setup-help",
                                    self.t("modal.sections.helpCenter"),
                                    setup_docs_url,
                                    cx,
                                )),
                        )
                        .child(
                            p.primary("done", self.t("settings.channels.done"))
                                .on_press(close()),
                        ),
                )
            });
        let setup_key = match setup {
            Setup::Restore => 0u8,
            Setup::Model(_) => 1u8,
        };
        let layer = &self.guide.setup_overlay;
        page.child(
            row()
                .id("guide-shade")
                .absolute()
                .inset_0()
                .justify_center()
                .occlude()
                .map(crate::access::modal)
                .on_click(close())
                .child(layer.scrim(black().opacity(if p.dark { 0.48 } else { 0.25 }), w))
                .child(layer.panel.show(setup_key, crate::motion::Effect::Dialog, panel, w)),
        )
    }
}
