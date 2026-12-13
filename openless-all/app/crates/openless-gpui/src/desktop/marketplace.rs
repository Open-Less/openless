use super::{Desktop, Page};
use gpui::{Context, Div, FontWeight, PromptButton, PromptLevel, div, prelude::*};
use gpui_component::input::Input;
use openless_core::{
    domains::{OAuthDeviceFlow, OAuthPollResult},
    style_packs::StylePackKind,
};
use std::time::{Duration, Instant};

pub(super) struct Workspace {
    pub sort: &'static str,
    uploading: bool,
    login: Option<OAuthDeviceFlow>,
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

    fn market_login(&mut self, cx: &mut Context<Self>) {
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
                        view.notice = Some(
                            view.t("marketplace.oauth.successAs")
                                .replace("{{login}}", &login),
                        );
                        view.reload(cx);
                    }
                    Err(error) => view.notice = Some(error.to_string()),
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

    pub(super) fn marketplace(&self, cx: &Context<Self>) -> Div {
        let mut toolbar = self.row().flex_wrap().child(
            div().min_w_0().flex_1().child(
                Input::new(&self.input)
                    .prefix(crate::assets::icon("search"))
                    .cleanable(true),
            ),
        );
        for (key, sort) in [
            ("marketplace.sortPopular", "popular"),
            ("marketplace.sortNew", "new"),
            ("marketplace.sortLiked", "liked"),
            ("marketplace.myPacks.buttonLabel", "mine"),
        ] {
            toolbar = toolbar.child(
                self.button(key, self.t(key), cx, move |view, _, cx| {
                    if matches!(sort, "liked" | "mine") && !view.data.market_auth {
                        view.market_login(cx);
                        return;
                    }
                    view.market.sort = sort;
                    view.market.uploading = false;
                    view.market.preview = None;
                    view.reload(cx);
                })
                .when(self.market.sort == sort, |b| b.bg(self.colors.active)),
            );
        }
        toolbar = toolbar.child(self.icon_button(
            "refresh-market",
            "refresh",
            self.t("marketplace.refreshBtn"),
            cx,
            |view, _, cx| view.reload(cx),
        ));
        toolbar = if self.data.market_auth {
            toolbar.child(
                self.button(
                    "market-upload",
                    self.t("marketplace.uploadBtn"),
                    cx,
                    |view, _, cx| {
                        view.market.uploading = !view.market.uploading;
                        cx.notify();
                    },
                )
                .bg(self.colors.ink)
                .text_color(self.colors.surface),
            )
        } else {
            toolbar.child(
                self.button(
                    "market-login",
                    self.t("marketplace.oauth.loginBtn"),
                    cx,
                    |view, _, cx| view.market_login(cx),
                )
                .bg(self.colors.active),
            )
        };
        let mut panel = div().flex().flex_col().gap_3().child(toolbar);
        if let Some(flow) = &self.market.login {
            let code = flow.user_code.clone();
            let uri = flow.verification_uri.clone();
            panel = panel.child(
                self.card()
                    .child(self.t("marketplace.oauth.title"))
                    .child(
                        self.label(
                            self.t("marketplace.oauth.browserHint")
                                .replace("{{uri}}", &uri),
                        ),
                    )
                    .child(
                        self.row()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(code.clone()))
                            .child(self.icon_button(
                                "oauth-copy",
                                "copy",
                                self.t("common.copy"),
                                cx,
                                move |view, _, cx| view.copy(code.clone(), cx),
                            ))
                            .child(self.button(
                                "oauth-open",
                                self.t("marketplace.oauth.openBrowserBtn"),
                                cx,
                                move |_, _, cx| {
                                    if uri.starts_with("https://") {
                                        cx.open_url(&uri);
                                    }
                                },
                            ))
                            .child(self.button(
                                "oauth-cancel",
                                self.t("common.cancel"),
                                cx,
                                |view, _, cx| {
                                    view.exit_market();
                                    view.reload(cx);
                                },
                            )),
                    ),
            )
        } else if self.market.login_task.is_some() {
            panel = panel.child(self.label(self.t("marketplace.oauth.generating")));
        }
        if self.market.uploading {
            let mut upload = self.card().child(self.t("marketplace.uploadTitle"));
            let packs: Vec<_> = self
                .data
                .packs
                .iter()
                .filter(|pack| pack.kind == StylePackKind::Imported)
                .collect();
            if packs.is_empty() {
                upload = upload.child(self.label(self.t("marketplace.uploadNoLocal")));
            }
            for (i, pack) in packs.into_iter().enumerate() {
                let id = pack.id.clone();
                let name = pack.name.clone();
                let origin = pack.origin_pack_id.clone();
                upload = upload.child(self.row().justify_between().child(name.clone()).child(
                    self.button(
                        ("publish", i),
                        self.t("marketplace.upload.confirmBtn"),
                        cx,
                        move |view, window, cx| {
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
                            view.perform(cx, async move {
                                if answer.await? == 0 {
                                    backend.services().marketplace.upload(id, origin).await?;
                                }
                                Ok(())
                            });
                        },
                    ),
                ));
            }
            return panel.child(upload);
        }
        let mine = self.market.sort == "mine";
        if self.data.marketplace.is_empty() && !self.loading && self.notice.is_none() {
            let hint = match self.market.sort {
                "liked" => "marketplace.likedEmpty",
                "mine" => "marketplace.myPacks.emptyTitle",
                _ => "marketplace.empty",
            };
            panel = panel.child(
                self.card()
                    .child(self.t(hint))
                    .child(self.label(self.t("marketplace.emptyHint"))),
            );
        }
        for (index, item) in self.data.marketplace.iter().enumerate() {
            let like = item.id.clone();
            let download = like.clone();
            let install = like.clone();
            let detail = like.clone();
            let remove = like.clone();
            let name = item.name.clone();
            let mut actions = self
                .row()
                .child(
                    self.button(
                        ("like", index),
                        format!("{}  {}", self.t("marketplace.likeBtn"), item.like_count),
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
                    )
                    .when(self.data.liked.contains(&item.id), |b| {
                        b.text_color(self.colors.accent).bg(self.colors.active)
                    }),
                )
                .child(self.label(format!("↓ {}", item.download_count)))
                .child(div().flex_1());
            if mine {
                actions = actions.child(self.button(
                    ("withdraw", index),
                    self.t("marketplace.detail.withdrawBtn"),
                    cx,
                    move |view, window, cx| {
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
                .child(self.button(
                    ("download", index),
                    self.t("marketplace.downloadZipBtn"),
                    cx,
                    move |view, _, cx| view.export_pack(download.clone(), true, cx),
                ))
                .child(
                    self.button(
                        ("install", index),
                        self.t("marketplace.installBtn"),
                        cx,
                        move |view, _, cx| {
                            let id = install.clone();
                            let backend = view.backend.clone();
                            view.perform(cx, async move {
                                backend.services().marketplace.install(id).await?;
                                Ok(())
                            });
                        },
                    )
                    .bg(self.colors.ink)
                    .text_color(self.colors.surface),
                );
            panel = panel.child(
                self.card()
                    .child(
                        self.row()
                            .child(
                                self.button(
                                    ("details", index),
                                    item.name.clone(),
                                    cx,
                                    move |view, _, cx| view.market_detail(detail.clone(), cx),
                                )
                                .min_w_0()
                                .flex_1()
                                .justify_start()
                                .px_0()
                                .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(
                                self.label(format!("@{}  ·  v{}", item.author_login, item.version)),
                            ),
                    )
                    .child(self.label(item.description.clone()))
                    .when_some(
                        self.market
                            .preview
                            .as_ref()
                            .filter(|(id, _)| id == &item.id),
                        |card, (_, text)| {
                            card.child(
                                div()
                                    .bg(self.colors.surface)
                                    .rounded_lg()
                                    .p_3()
                                    .child(text.clone()),
                            )
                        },
                    )
                    .child(actions),
            );
        }
        panel
    }
}
