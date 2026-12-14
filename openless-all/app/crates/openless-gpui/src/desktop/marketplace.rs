use super::components::{ButtonSize, ButtonVariant, EmptyStateKind, PillSize, PillTone};
use super::theme::RADIUS_PANEL;
use super::{Desktop, Page};
use gpui::{AnyElement, Context, Div, FontWeight, PromptButton, PromptLevel, Window, div, prelude::*, px};
use openless_core::{
    domains::{OAuthDeviceFlow, OAuthPollResult},
    style_packs::StylePackKind,
};
use std::time::{Duration, Instant};

pub(super) struct Workspace {
    pub sort: &'static str,
    uploading: bool,
    pub(super) login: Option<OAuthDeviceFlow>,
    preview: Option<(String, String)>,
    search: Option<gpui::Task<()>>,
    login_task: Option<gpui::Task<()>>,
    detail: Option<gpui::Task<()>>,
}

impl Default for Workspace {
    fn default() -> Self {
        Self {
            sort: "popular",
            uploading: false,
            login: None,
            preview: None,
            search: None,
            login_task: None,
            detail: None,
        }
    }
}

impl Desktop {
    pub(super) fn market_query_changed(&mut self, cx: &mut Context<Self>) {
        self.request += 1;
        self.market.search = Some(cx.spawn(async move |view, cx| {
            gpui::Timer::after(Duration::from_millis(210)).await;
            let _ = view.update(cx, |view, cx| {
                if view.page == Page::Marketplace {
                    view.reload(cx);
                }
            });
        }));
    }

    pub(super) fn exit_market(&mut self) {
        if let Some(flow) = self.market.login.take() {
            let service = self.backend.services().marketplace.clone();
            tokio::spawn(async move {
                let _ = service.cancel_device_flow(Some(flow.flow_id)).await;
            });
        }
        self.market = Workspace::default();
    }

    pub(super) fn market_login(&mut self, cx: &mut Context<Self>) {
        if self.market.login_task.is_some() {
            return;
        }
        let service = self.backend.services().marketplace.clone();
        self.market.login_task = Some(cx.spawn(async move |view, cx| {
            let worker = service.clone();
            let login = async {
                let flow = tokio::spawn(async move { worker.start_device_flow().await }).await??;
                let expires = Instant::now() + Duration::from_secs(flow.expires_in_secs.min(1800));
                let mut delay = flow.interval_secs.clamp(1, 60);
                let id = flow.flow_id.clone();
                view.update(cx, |view, cx| {
                    view.market.login = Some(flow);
                    cx.notify();
                })?;
                while Instant::now() < expires {
                    gpui::Timer::after(Duration::from_secs(delay)).await;
                    let task = service.poll_device_flow(id.clone());
                    match tokio::spawn(task).await?? {
                        OAuthPollResult::Authorized { login } => {
                            return Ok::<_, anyhow::Error>(login);
                        }
                        OAuthPollResult::Pending => {}
                        OAuthPollResult::SlowDown => delay = delay.saturating_add(5),
                        OAuthPollResult::Error { message } => anyhow::bail!(message),
                    }
                }
                let _ = tokio::spawn(service.cancel_device_flow(Some(id))).await;
                anyhow::bail!("OAuth session expired")
            }
            .await;
            let _ = view.update(cx, |view, cx| {
                view.market.login = None;
                view.market.login_task = None;
                match login {
                    Ok(login) => {
                        view.show_toast(
                            view.t("marketplace.oauth.successAs")
                                .replace("{{login}}", &login),
                            false,
                            cx,
                        );
                        view.reload(cx);
                    }
                    Err(error) => view.show_toast(error.to_string(), true, cx),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn market_detail(&mut self, id: String, cx: &mut Context<Self>) {
        if self
            .market
            .preview
            .as_ref()
            .is_some_and(|(current, _)| current == &id)
        {
            self.market.preview = None;
            self.market.detail = None;
            cx.notify();
            return;
        }
        self.market.preview = Some((id.clone(), self.t("common.loading")));
        let service = self.backend.services().marketplace.clone();
        self.market.detail = Some(cx.spawn(async move |view, cx| {
            let result = tokio::spawn(service.detail(id.clone())).await;
            let _ = view.update(cx, |view, cx| {
                if !view
                    .market
                    .preview
                    .as_ref()
                    .is_some_and(|(current, _)| current == &id)
                {
                    return;
                }
                let text = match result {
                    Ok(Ok(item)) => item.prompt,
                    Ok(Err(error)) => error.to_string(),
                    Err(error) => error.to_string(),
                };
                view.market.preview = Some((id, text));
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn marketplace_header_actions(&self, cx: &Context<Self>) -> AnyElement {
        let s = self.scale();
        let mut bar = self.row().gap(px(8. * s));
        if self.data.market_auth {
            let login = self
                .backend
                .get_preferences()
                .marketplace_dev_login
                .trim()
                .to_owned();
            if !login.is_empty() {
                bar = bar.child(self.pill(
                    format!("@{login}"),
                    PillTone::Default,
                    PillSize::Md,
                ));
            }
            bar = bar
                .child(self.ol_button_icon(
                    "market-mine-btn",
                    "user",
                    self.t("marketplace.myPacks.buttonLabel"),
                    if self.market.sort == "mine" {
                        ButtonVariant::Blue
                    } else {
                        ButtonVariant::Secondary
                    },
                    ButtonSize::Sm,
                    cx,
                    |view, _, cx| {
                        view.market.sort = if view.market.sort == "mine" {
                            "popular"
                        } else {
                            "mine"
                        };
                        view.market.uploading = false;
                        view.market.preview = None;
                        view.reload(cx);
                    },
                ))
                .child(self.ol_button_icon(
                    "market-upload",
                    "upload",
                    self.t("marketplace.uploadBtn"),
                    ButtonVariant::Primary,
                    ButtonSize::Sm,
                    cx,
                    |view, _, cx| {
                        view.market.uploading = !view.market.uploading;
                        cx.notify();
                    },
                ));
        } else {
            bar = bar.child(self.ol_button_icon(
                "market-login",
                "user",
                self.t("marketplace.oauth.loginBtn"),
                ButtonVariant::Secondary,
                ButtonSize::Sm,
                cx,
                |view, _, cx| view.market_login(cx),
            ));
        }
        bar.into_any_element()
    }

    pub(super) fn marketplace(&self, window: &Window, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let c = self.colors;
        let width = self.content_width(window);
        let columns = if width >= 900. {
            3
        } else if width >= 560. {
            2
        } else {
            1
        };

        let mut sort_bar = self.segmented_track().flex_nowrap();
        for (key, sort) in [
            ("marketplace.sortPopular", "popular"),
            ("marketplace.sortNew", "new"),
            ("marketplace.sortLiked", "liked"),
        ] {
            sort_bar = sort_bar.child(self.segmented_option(
                key,
                self.t(key),
                None,
                self.market.sort == sort,
                false,
                cx,
                move |view, _, cx| {
                    if sort == "liked" && !view.data.market_auth {
                        view.market_login(cx);
                        return;
                    }
                    view.market.sort = sort;
                    view.market.uploading = false;
                    view.market.preview = None;
                    view.reload(cx);
                },
            ));
        }

        let toolbar = self
            .row()
            .flex_wrap()
            .justify_between()
            .gap(px(10. * s))
            .child(
                self.row()
                    .gap(px(8. * s))
                    .child(sort_bar)
                    .child(self.icon_button(
                        "refresh-market",
                        "refresh",
                        self.t("marketplace.refreshBtn"),
                        cx,
                        |view, _, cx| view.reload(cx),
                    )),
            )
            .child(self.expanding_search("market-search", &self.input, self.search_open, cx));

        let mut panel = div().flex().flex_col().gap(px(16. * s)).child(toolbar);
        if let Some(flow) = &self.market.login {
            let code = flow.user_code.clone();
            let uri = flow.verification_uri.clone();
            panel = panel.child(
                self.card()
                    .child(
                        div()
                            .text_size(px(15. * s))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.t("marketplace.oauth.title")),
                    )
                    .child(
                        self.label(
                            self.t("marketplace.oauth.browserHint")
                                .replace("{{uri}}", &uri),
                        ),
                    )
                    .child(
                        self.row()
                            .flex_wrap()
                            .gap(px(8. * s))
                            .child(self.kbd_badge(code.clone()))
                            .child(self.icon_button(
                                "oauth-copy",
                                "copy",
                                self.t("common.copy"),
                                cx,
                                move |view, _, cx| view.copy(code.clone(), cx),
                            ))
                            .child(self.ol_button(
                                "oauth-open",
                                self.t("marketplace.oauth.openBrowserBtn"),
                                ButtonVariant::Blue,
                                ButtonSize::Sm,
                                cx,
                                move |_, _, cx| {
                                    if uri.starts_with("https://") {
                                        cx.open_url(&uri);
                                    }
                                },
                            ))
                            .child(self.ol_button(
                                "oauth-cancel",
                                self.t("common.cancel"),
                                ButtonVariant::Secondary,
                                ButtonSize::Sm,
                                cx,
                                |view, _, cx| {
                                    view.exit_market();
                                    view.reload(cx);
                                },
                            )),
                    ),
            )
        } else if self.market.login_task.is_some() {
            panel = panel.child(self.empty_state_row(
                EmptyStateKind::Neutral,
                self.t("marketplace.oauth.generating"),
                None,
            ));
        }
        if self.market.uploading {
            let mut upload = self.card().child(
                div()
                    .text_size(px(15. * s))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.t("marketplace.uploadTitle")),
            );
            let packs: Vec<_> = self
                .data
                .packs
                .iter()
                .filter(|pack| pack.kind == StylePackKind::Imported)
                .collect();
            if packs.is_empty() {
                upload = upload.child(self.empty_state_card(
                    "archive",
                    EmptyStateKind::Neutral,
                    self.t("marketplace.uploadNoLocal"),
                    None,
                    None,
                ));
            }
            for (i, pack) in packs.into_iter().enumerate() {
                let id = pack.id.clone();
                let name = pack.name.clone();
                let origin = pack.origin_pack_id.clone();
                upload = upload.child(
                    self.inset_frame()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px(px(14. * s))
                        .py(px(10. * s))
                        .border_1()
                        .border_color(c.line)
                        .child(div().font_weight(FontWeight::MEDIUM).child(name.clone()))
                        .child(self.ol_button(
                            ("publish", i),
                            self.t("marketplace.upload.confirmBtn"),
                            ButtonVariant::Blue,
                            ButtonSize::Sm,
                            cx,
                            move |view, window, cx| {
                                if view.pending {
                                    return;
                                }
                                let answer = window.prompt(
                                    PromptLevel::Warning,
                                    &view.t("marketplace.uploadTitle"),
                                    Some(&name),
                                    &[
                                        PromptButton::ok(view.t("marketplace.upload.confirmBtn")),
                                        PromptButton::cancel(view.t("common.cancel")),
                                    ],
                                    cx,
                                );
                                let backend = view.backend.clone();
                                let id = id.clone();
                                let origin = origin.clone();
                                cx.spawn_in(window, async move |view, cx| {
                                    if !matches!(answer.await, Ok(0)) {
                                        return;
                                    }
                                    let _ = view.update_in(cx, |view, _, cx| {
                                        if view.pending {
                                            return;
                                        }
                                        view.market.uploading = false;
                                        view.pending_toast = Some(view.t("marketplace.uploaded"));
                                        let backend = backend.clone();
                                        let id = id.clone();
                                        let origin = origin.clone();
                                        view.perform(cx, async move {
                                            backend.services().marketplace.upload(id, origin).await?;
                                            Ok(())
                                        });
                                    });
                                })
                                .detach();
                            },
                        )),
                );
            }
            return panel.child(upload);
        }
        let mine = self.market.sort == "mine";
        if self.data.marketplace.is_empty() {
            if self.loading {
                let mut skel = div().flex().flex_col().gap(px(14. * s));
                for _ in 0..2 {
                    let mut row = div().flex().gap(px(14. * s));
                    for _ in 0..columns {
                        row = row.child(
                            div()
                                .flex_1()
                                .h(px(164. * s))
                                .rounded(px(24. * s))
                                .bg(c.surface_2),
                        );
                    }
                    skel = skel.child(row);
                }
                return panel.child(skel);
            }
            if self.notice.is_none() {
                let hint = match self.market.sort {
                    "liked" => "marketplace.likedEmpty",
                    "mine" => "marketplace.myPacks.emptyTitle",
                    _ => "marketplace.empty",
                };
                return panel.child(self.empty_state_page(
                    "archive",
                    EmptyStateKind::Normal,
                    self.t(hint),
                    self.t_opt("marketplace.emptyHint")
                        .map(gpui::SharedString::from),
                    None,
                ));
            }
        }

        let mut grid = div().flex().flex_col().gap(px(14. * s));
        for chunk in self.data.marketplace.chunks(columns) {
            let mut row = div().flex().gap(px(14. * s)).w_full();
            for item in chunk {
                let like = item.id.clone();
                let download = like.clone();
                let install = like.clone();
                let detail = like.clone();
                let remove = like.clone();
                let name = item.name.clone();
                let liked = self.data.liked.contains(&item.id);
                let mut actions = self
                    .row()
                    .gap(px(6. * s))
                    .flex_wrap()
                    .child(self.ol_button(
                        gpui::SharedString::from(format!("like-{}", item.id)),
                        format!("♥ {}", item.like_count),
                        if liked {
                            ButtonVariant::DangerGhost
                        } else {
                            ButtonVariant::Ghost
                        },
                        ButtonSize::Sm,
                        cx,
                        move |view, _, cx| {
                            if !view.data.market_auth {
                                view.market_login(cx);
                                return;
                            }
                            let id = like.clone();
                            let backend = view.backend.clone();
                            view.perform(cx, async move {
                                backend.services().marketplace.toggle_like(id).await?;
                                Ok(())
                            });
                        },
                    ))
                    .child(self.label(format!("↓ {}", item.download_count)))
                    .child(div().flex_1());
                if mine {
                    actions = actions.child(self.ol_button(
                        gpui::SharedString::from(format!("withdraw-{}", item.id)),
                        self.t("marketplace.detail.withdrawBtn"),
                        ButtonVariant::DangerGhost,
                        ButtonSize::Sm,
                        cx,
                        move |view, window, cx| {
                            if view.pending {
                                return;
                            }
                            let answer = window.prompt(
                                PromptLevel::Warning,
                                &view
                                    .t("marketplace.detail.withdrawScope")
                                    .replace("{{name}}", &name),
                                None,
                                &[
                                    PromptButton::ok(view.t("marketplace.detail.withdrawBtn")),
                                    PromptButton::cancel(view.t("common.cancel")),
                                ],
                                cx,
                            );
                            let id = remove.clone();
                            let backend = view.backend.clone();
                            view.perform(cx, async move {
                                if answer.await? == 0 {
                                    backend.services().marketplace.delete(id).await?;
                                }
                                Ok(())
                            });
                        },
                    ));
                }
                actions = actions
                    .child(self.ol_icon_button(
                        gpui::SharedString::from(format!("dl-{}", item.id)),
                        "download",
                        self.t("marketplace.downloadZipBtn"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        move |view, _, cx| view.export_pack(download.clone(), true, cx),
                    ))
                    .child(self.ol_button(
                        gpui::SharedString::from(format!("inst-{}", item.id)),
                        self.t("marketplace.installBtn"),
                        ButtonVariant::Blue,
                        ButtonSize::Sm,
                        cx,
                        move |view, _, cx| {
                            let id = install.clone();
                            let backend = view.backend.clone();
                            view.perform(cx, async move {
                                backend.services().marketplace.install(id).await?;
                                Ok(())
                            });
                        },
                    ));

                row = row.child(
                    self.card()
                        .flex_1()
                        .min_w_0()
                        .gap(px(10. * s))
                        .child(
                            self.row()
                                .justify_between()
                                .gap(px(8. * s))
                                .child(
                                    div()
                                        .id(gpui::SharedString::from(format!(
                                            "mkt-detail-{}",
                                            item.id
                                        )))
                                        .tab_index(0)
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .cursor_pointer()
                                        .text_size(px(15. * s))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(c.ink)
                                        .hover(move |st| st.text_color(c.blue))
                                        .child(item.name.clone())
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            view.market_detail(detail.clone(), cx);
                                        })),
                                )
                                .when(mine, |row| {
                                    let state = self
                                        .data
                                        .marketplace_states
                                        .get(&item.id)
                                        .map(String::as_str)
                                        .unwrap_or("unknown");
                                    let tone = match state {
                                        "approved" => PillTone::Ok,
                                        "pending" | "rejected" => PillTone::Warn,
                                        _ => PillTone::Default,
                                    };
                                    let key = format!("marketplace.state.{state}");
                                    let text = self.t(&key);
                                    row.child(self.pill(
                                        if text == key { state.to_owned() } else { text },
                                        tone,
                                        PillSize::Sm,
                                    ))
                                })
                                .child(self.pill(
                                    format!("v{}", item.version),
                                    PillTone::Outline,
                                    PillSize::Sm,
                                )),
                        )
                        .child(
                            self.label(format!("@{}", item.author_login))
                                .text_size(px(11.5 * s))
                                .text_color(c.ink_4),
                        )
                        .child(
                            div()
                                .text_size(px(12.5 * s))
                                .line_height(px(19. * s))
                                .text_color(c.ink_3)
                                .line_clamp(3)
                                .child(item.description.clone()),
                        )
                        .when_some(
                            self.market
                                .preview
                                .as_ref()
                                .filter(|(id, _)| id == &item.id),
                            |card, (_, text)| {
                                card.child(
                                    div()
                                        .p(px(10. * s))
                                        .rounded(px(RADIUS_PANEL * s))
                                        .bg(c.surface)
                                        .border_1()
                                        .border_color(c.line)
                                        .text_size(px(12. * s))
                                        .text_color(c.ink_2)
                                        .child(text.clone()),
                                )
                            },
                        )
                        .child(div().flex_1())
                        .child(actions),
                );
            }
            for _ in chunk.len()..columns {
                row = row.child(div().flex_1());
            }
            grid = grid.child(row);
        }
        panel.child(grid)
    }
}
