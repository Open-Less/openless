use super::*;
use crate::shell::Page;
use openless_core::{
    MarketplaceDetail, MarketplaceListItem as Item, MarketplaceQuery, OAuthDeviceFlow,
    OAuthPollResult,
};
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

pub struct Market {
    tab: usize,
    request: u64,
    detail_request: u64,
    loading: bool,
    error: Option<SharedString>,
    items: Vec<Item>,
    liked: HashSet<String>,
    mine: HashMap<String, String>,
    pub(crate) detail: Option<MarketplaceDetail>,
    pub(crate) detail_origin: Option<Point<Pixels>>,
    pub(crate) loaded_at: Instant,
    installing: Option<String>,
    pub(super) signed_in: bool,
    authorizing: bool,
    flow: Option<OAuthDeviceFlow>,
    auth_generation: u64,
    upload: Option<String>,
}

impl Default for Market {
    fn default() -> Self {
        Self {
            tab: 0,
            request: 0,
            detail_request: 0,
            loading: false,
            error: None,
            items: Vec::new(),
            liked: HashSet::new(),
            mine: HashMap::new(),
            detail: None,
            detail_origin: None,
            loaded_at: Instant::now(),
            installing: None,
            signed_in: false,
            authorizing: false,
            flow: None,
            auth_generation: 0,
            upload: None,
        }
    }
}

impl Workspace {
    pub fn market_search(&mut self, cx: &mut Context<Self>) {
        self.packs.market.request += 1;
        let seq = self.packs.market.request;
        cx.spawn(async move |view, cx| {
            Timer::after(Duration::from_millis(240)).await;
            let _ = view.update(cx, |s, cx| {
                if s.page == Page::Marketplace && s.packs.market.request == seq {
                    s.market_load(cx);
                }
            });
        })
        .detach();
    }
    pub fn market_load(&mut self, cx: &mut Context<Self>) {
        let query = self.input_value("search", cx).trim().to_string();
        let m = &mut self.packs.market;
        m.request += 1;
        m.loading = true;
        m.error = None;
        let seq = m.request;
        let tab = m.tab;
        let service = self.desktop.core.services().marketplace.clone();
        cx.notify();
        self.work(
            cx,
            async move {
                let search = MarketplaceQuery {
                    query: (!query.is_empty()).then(|| query.clone()),
                    sort: Some(if tab == 1 { "new" } else { "popular" }.into()),
                    limit: Some(50),
                };
                let (items, auth) = tokio::join!(
                    async {
                        if tab == 3 {
                            Ok(vec![])
                        } else {
                            service.list(search).await
                        }
                    },
                    service.auth_status()
                );
                let signed = auth.is_ok_and(|s| s.signed_in);
                let mut items = items?;
                let mut own = HashMap::new();
                if tab == 3 && signed {
                    let filter = query.to_lowercase();
                    for remote in service.my_packs().await? {
                        let item = remote.summary;
                        if !format!("{} {} {}", item.name, item.description, item.tags.join(" "))
                            .to_lowercase()
                            .contains(&filter)
                        {
                            continue;
                        }
                        own.insert(item.id.clone(), remote.state);
                        items.push(item);
                    }
                }
                let liked = if signed {
                    match service.my_likes().await {
                        Ok(ids) => ids.into_iter().collect(),
                        Err(error) if tab == 2 => return Err(error.into()),
                        Err(_) => HashSet::new(),
                    }
                } else {
                    HashSet::new()
                };
                if tab == 2 {
                    items.retain(|r| liked.contains(&r.id));
                }
                Ok((items, own, signed, liked))
            },
            move |s, result, cx| {
                let m = &mut s.packs.market;
                if m.request != seq {
                    return;
                }
                m.loading = false;
                match result {
                    Ok((items, own, signed, liked)) => {
                        let authors: Vec<String> = items
                            .iter()
                            .map(|item| item.author_login.clone())
                            .collect();
                        m.items = items;
                        m.mine = own;
                        m.signed_in = signed;
                        m.liked = liked;
                        m.loaded_at = Instant::now();
                        for author in authors {
                            s.prefetch_avatar(&author, None, cx);
                        }
                        if signed {
                            let me = s.prefs.marketplace_dev_login.clone();
                            s.prefetch_avatar(&me, None, cx);
                        }
                    }
                    Err(error) => {
                        m.error = Some(error.to_string().into());
                    }
                }
            },
        );
    }
    fn marketplace_detail(&mut self, id: &str, cx: &mut Context<Self>) {
        let origin = self.ui.last_click_pos;
        let m = &mut self.packs.market;
        m.detail_origin = origin;
        m.detail_request += 1;
        let seq = m.detail_request;
        let key = id.to_owned();
        let service = self.desktop.core.services().marketplace.clone();
        self.work(
            cx,
            async move { Ok(service.detail(key).await?) },
            move |s, result, cx| {
                if seq != s.packs.market.detail_request || s.page != Page::Marketplace {
                    return;
                }
                match result {
                    Ok(details) => {
                        let author = details.summary.author_login.clone();
                        s.packs.market.detail = Some(details);
                        s.prefetch_avatar(&author, None, cx);
                    }
                    Err(e) => s.toast(
                        s.lang
                            .fmt("marketplace.errors.detail", &[("err", e.to_string())]),
                        true,
                        cx,
                    ),
                }
            },
        );
    }
    fn install(&mut self, id: String, cx: &mut Context<Self>) {
        if self.packs.market.installing.is_some() {
            return;
        }
        self.packs.market.installing = Some(id.clone());
        cx.notify();
        let service = self.desktop.core.services().marketplace.clone();
        self.work(
            cx,
            async move { Ok(service.install(id).await?) },
            |s, result, cx| {
                s.packs.market.installing = None;
                match result {
                    Ok(pack) => {
                        s.toast(
                            s.lang.fmt("marketplace.installed", &[("name", pack.name)]),
                            false,
                            cx,
                        );
                        s.reload(cx);
                    }
                    Err(err) => s.toast(
                        s.lang
                            .fmt("marketplace.errors.install", &[("err", err.to_string())]),
                        true,
                        cx,
                    ),
                }
            },
        );
    }
    fn download(&self, id: String, cx: &mut Context<Self>) {
        let service = self.desktop.core.services().marketplace.clone();
        let runtime = tokio::runtime::Handle::current();
        self.save_to(super::files::archive_name(&id), cx, move |path| {
            let data = runtime.block_on(service.download_archive(id))?;
            let mut tmp = tempfile::NamedTempFile::new_in(
                path.parent()
                    .ok_or_else(|| anyhow::anyhow!("Invalid path"))?,
            )?;
            std::io::Write::write_all(&mut tmp, &data)?;
            tmp.persist(path)?;
            Ok(())
        });
    }
    fn like(&mut self, id: String, w: &mut Window, cx: &mut Context<Self>) {
        if !self.packs.market.signed_in {
            self.sign_in(w, cx);
            return;
        }
        let service = self.desktop.core.services().marketplace.clone();
        let target = id.clone();
        self.work(
            cx,
            async move { Ok(service.toggle_like(id).await?) },
            move |s, result, cx| match result {
                Ok(value) => {
                    let m = &mut s.packs.market;
                    if value.already_liked {
                        m.liked.insert(target.clone());
                    } else {
                        m.liked.remove(&target);
                    }
                    if let Some(detail) = m.detail.as_mut().filter(|p| p.summary.id == target) {
                        detail.summary.like_count = value.like_count;
                    }
                    for row in &mut m.items {
                        if row.id == target {
                            row.like_count = value.like_count;
                        }
                    }
                    if m.tab == 2 {
                        m.items.retain(|p| m.liked.contains(&p.id));
                    }
                }
                Err(err) => s.toast(
                    s.lang
                        .fmt("marketplace.errors.like", &[("err", err.to_string())]),
                    true,
                    cx,
                ),
            },
        );
    }

    pub fn sign_in(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.packs.market.authorizing {
            return;
        }
        self.packs.market.authorizing = true;
        self.packs.market.auth_generation += 1;
        let epoch = self.packs.market.auth_generation;
        let service = self.desktop.core.services().marketplace.clone();
        self.dialog(
            self.t("marketplace.oauth.title"),
            "",
            self.t("marketplace.oauth.openBrowserBtn"),
            vec![],
            w,
            cx,
            |s, _, _, cx| {
                if let Some(flow) = &s.packs.market.flow
                    && flow.verification_uri.starts_with("https://")
                {
                    cx.open_url(&flow.verification_uri);
                }
            },
        );
        let serial = self.modal_id();
        self.dialog_content(|s, cx| {
            let p = s.p;
            if let Some(flow) = &s.packs.market.flow {
                let code = flow.user_code.clone();
                col()
                    .gap(dp(12.))
                    .child(paragraph(
                        s.lang.fmt(
                            "marketplace.oauth.browserHint",
                            &[("uri", flow.verification_uri.clone())],
                        ),
                        13.,
                        p.secondary,
                    ))
                    .child(
                        row()
                            .p(dp(14.))
                            .rounded(dp(14.))
                            .bg(p.surface)
                            .justify_between()
                            .child(label(code.clone(), 22., p.ink).font_family(p.fonts.code))
                            .child(
                                p.tool("copy-code", "copy", s.t("common.copy")).on_press(
                                    s.click(cx, move |s, _, cx| s.copy(code.clone(), cx)),
                                ),
                            ),
                    )
                    .child(label(s.t("marketplace.oauth.waiting"), 12., p.muted))
            } else {
                col().child(label(s.t("marketplace.oauth.generating"), 14., p.muted))
            }
        });
        let stop = service.clone();
        self.on_cancel(move || {
            tokio::spawn(async move {
                let _ = stop.cancel_device_flow(None).await;
            });
        });
        cx.spawn(async move |view, cx| {
            let operation =
                tokio::spawn(
                    async move { Ok::<_, anyhow::Error>(service.start_device_flow().await?) },
                );
            let result = operation.await.map_err(anyhow::Error::from).and_then(|r| r);
            let flow = match result {
                Ok(flow) => flow,
                Err(err) => {
                    let _ = view.update(cx, |s, cx| {
                        s.packs.market.authorizing = false;
                        if serial == s.modal_id() && s.has_dialog() {
                            s.confirmed(cx);
                            s.toast(err.to_string(), true, cx);
                        }
                    });
                    return;
                }
            };
            let mut interval = flow.interval_secs.max(1);
            let end =
                std::time::Instant::now() + Duration::from_secs(flow.expires_in_secs.min(3600));
            let id = flow.flow_id.clone();
            let Ok(service) = view.update(cx, |s, cx| {
                if s.modal_id() == serial && s.has_dialog() {
                    s.packs.market.flow = Some(flow);
                    cx.notify();
                }
                s.desktop.core.services().marketplace.clone()
            }) else {
                return;
            };
            loop {
                Timer::after(Duration::from_secs(interval.min(60))).await;
                let active = view
                    .update(cx, |s, _| {
                        s.modal_id() == serial
                            && s.has_dialog()
                            && s.packs.market.auth_generation == epoch
                    })
                    .unwrap_or(false);
                if !active {
                    let _ = view.update(cx, |s, _| {
                        if s.packs.market.auth_generation == epoch {
                            s.packs.market.authorizing = false;
                            s.packs.market.flow = None;
                        }
                    });
                    let _ = tokio::spawn(service.cancel_device_flow(Some(id))).await;
                    return;
                }
                let result = if std::time::Instant::now() >= end {
                    OAuthPollResult::Error {
                        message: "GitHub device code expired".into(),
                    }
                } else {
                    match tokio::spawn(service.poll_device_flow(id.clone())).await {
                        Ok(Ok(r)) => r,
                        Ok(Err(error)) => OAuthPollResult::Error {
                            message: error.to_string(),
                        },
                        Err(_) => return,
                    }
                };
                match result {
                    OAuthPollResult::Pending => continue,
                    OAuthPollResult::SlowDown => {
                        interval = interval.saturating_add(5);
                        continue;
                    }
                    response => {
                        let _ = view.update(cx, |s, cx| {
                            if s.packs.market.auth_generation != epoch {
                                return;
                            }
                            s.packs.market.authorizing = false;
                            s.packs.market.flow = None;
                            if serial != s.modal_id() || !s.has_dialog() {
                                return;
                            }
                            s.confirmed(cx);
                            match response {
                                OAuthPollResult::Authorized { login } => {
                                    s.prefetch_avatar(&login, None, cx);
                                    s.edit("/marketplaceDevLogin", login.clone(), cx);
                                    s.packs.market.signed_in = true;
                                    s.refresh_cloud(cx);
                                    s.toast(
                                        s.lang.fmt(
                                            "marketplace.oauth.successAs",
                                            &[("login", login)],
                                        ),
                                        false,
                                        cx,
                                    );
                                    if s.page == Page::Marketplace {
                                        s.market_load(cx);
                                    }
                                }
                                OAuthPollResult::Error { message } => s.toast(message, true, cx),
                                _ => {}
                            }
                        });
                        break;
                    }
                }
            }
        })
        .detach();
    }

    pub(crate) fn publish(
        &mut self,
        key: &str,
        origin: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let login = self.prefs.marketplace_dev_login.clone();
        if login.trim().is_empty() {
            self.sign_in(w, cx);
            return;
        }
        let choices = self
            .styles
            .iter()
            .filter(|pack| pack.kind == StylePackKind::Imported)
            .map(|p| (p.id.clone(), format!("{} · {}", p.name, p.version)))
            .collect::<Vec<_>>();
        if choices.is_empty() {
            self.toast(self.t("marketplace.uploadNoLocal"), true, cx);
            return;
        }
        self.packs.market.upload = Some(
            choices
                .iter()
                .find(|(id, _)| id == key)
                .unwrap_or(&choices[0])
                .0
                .clone(),
        );
        self.dialog(
            self.t("marketplace.uploadTitle"),
            self.lang.fmt("marketplace.uploadHint", &[("login", login)]),
            self.t("marketplace.upload.confirmBtn"),
            vec![],
            w,
            cx,
            move |s, _, _, cx| {
                let Some(key) = s.packs.market.upload.clone() else {
                    return;
                };
                let service = s.desktop.core.services().marketplace.clone();
                let origin = origin.clone();
                s.save_dialog(
                    cx,
                    async move { Ok(service.upload(key, origin).await?) },
                    |s, _, cx| {
                        s.toast(s.t("marketplace.uploaded"), false, cx);
                        if s.page == Page::Marketplace {
                            s.market_load(cx);
                        }
                    },
                );
            },
        );
        self.dialog_content(move |s, cx| {
            let p = s.p;
            col().child(
                col()
                    .id("upload-packs")
                    .max_h(dp(285.))
                    .overflow_y_scroll()
                    .children(choices.iter().enumerate().map(|(index, (id, label_text))| {
                        let id = id.clone();
                        row()
                            .id(("upload", index))
                            .px(dp(10.))
                            .h(dp(38.))
                            .gap(dp(8.))
                            .rounded(dp(10.))
                            .cursor_pointer()
                            .hover(move |d| d.bg(p.surface))
                            .child(p.check(s.packs.market.upload.as_ref() == Some(&id)))
                            .child(label(label_text.clone(), 13., p.text))
                            .on_press(s.click(cx, move |s, _, cx| {
                                s.packs.market.upload = Some(id.clone());
                                cx.notify();
                            }))
                    })),
            )
        });
    }
    fn withdraw(&mut self, id: String, name: String, w: &mut Window, cx: &mut Context<Self>) {
        let title = self.t("marketplace.detail.withdrawBtn");
        self.destructive(
            title.clone(),
            self.lang
                .fmt("marketplace.detail.withdrawScope", &[("name", name)]),
            title,
            w,
            cx,
            move |s, _, cx| {
                let service = s.desktop.core.services().marketplace.clone();
                let id = id.clone();
                s.save_dialog(
                    cx,
                    async move { Ok(service.delete(id).await?) },
                    |s, _, cx| {
                        s.packs.market.detail = None;
                        s.market_load(cx);
                        s.toast(s.t("marketplace.detail.withdrawSuccess"), false, cx);
                    },
                );
            },
        );
    }

    /// `instant` is used by the detail overlay: its controls must be laid out
    /// and painted on the very first frame, so they skip the animated width
    /// measurement of [`MorphButton`] and never depend on a motion frame.
    fn item_actions(
        &self,
        scope: &'static str,
        item: &Item,
        instant: bool,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.p;
        let market = &self.packs.market;
        let installed = market.installing.as_ref() == Some(&item.id);
        let like = item.id.clone();
        let install = like.clone();
        let zip = like.clone();
        let withdraw = like.clone();
        let update = like.clone();
        let name = item.name.clone();
        let scoped = |action: &'static str| -> SharedString {
            format!("{scope}-{action}-{}", item.id).into()
        };
        row().gap(dp(6.)).flex_shrink_0().justify_end().when_else(
            market.tab == 3,
            |d| {
                d.child(
                    p.button(scoped("withdraw"), self.t("marketplace.detail.withdrawBtn"))
                        .text_color(p.red)
                        .on_press(self.click(cx, move |s, w, cx| {
                            s.withdraw(withdraw.clone(), name.clone(), w, cx)
                        })),
                )
                .child(
                    p.primary(
                        scoped("update"),
                        self.t("marketplace.myPacks.actions.update"),
                    )
                    .on_press(self.click(cx, move |s, w, cx| {
                        s.publish("", Some(update.clone()), w, cx)
                    })),
                )
            },
            |d| {
                let liked = market.liked.contains(&item.id);
                let like_name: SharedString =
                    format!("{} {}", if liked { "♥" } else { "♡" }, item.like_count).into();
                let like_id = scoped("like");
                let download_id = scoped("download");
                let install_morph_id = scoped("install");
                let install_btn_id = scoped("install-btn");
                let install_label = self.t("marketplace.installBtn");
                let install_name = install_label.clone();
                d.child(
                    p.control(like_id)
                        .named(like_name)
                        .h(dp(33.))
                        .px(dp(10.))
                        .gap(dp(4.))
                        .bg(p.surface)
                        .child(
                            row()
                                .w(dp(14.))
                                .justify_center()
                                .flex_shrink_0()
                                .child(if liked { "♥" } else { "♡" }),
                        )
                        .child(
                            p.numeric(item.like_count.to_string(), 13., p.text)
                                .min_w(dp(26.))
                                .justify_end()
                                .flex_shrink_0(),
                        )
                        .on_press(self.click(cx, move |s, w, cx| s.like(like.clone(), w, cx))),
                )
                .child(
                    p.tool(download_id, "download", self.t("marketplace.downloadZipBtn"))
                        .flex_shrink_0()
                        .on_press(self.click(cx, move |s, _, cx| s.download(zip.clone(), cx))),
                )
                .child({
                    // The shell handed to `MorphButton` must NOT carry a text
                    // child or its own h/px: `MorphButton` renders the label
                    // itself inside a shell it sizes (`w`/`h`/`px_0`) and
                    // centers (`justify_center`). Giving the shell a label
                    // child as well painted the text twice — once from the
                    // shell's left-aligned child, once from MorphButton's
                    // centered face — so the glyphs overlapped/misaligned.
                    // Height and horizontal padding likewise live only on
                    // MorphButton (`height`/`pad_x`), exactly as upstream.
                    let shell = p
                        .solid(install_btn_id, p.ink)
                        .named(install_name)
                        .when_else(
                            installed,
                            |d| d.opacity(0.6).cursor_default(),
                            |d| {
                                d.on_press(self.click(cx, move |s, _, cx| {
                                    s.install(install.clone(), cx)
                                }))
                            },
                        );
                    if instant {
                        // Detail overlay must paint on the first frame, so
                        // skip MorphButton's animated width measurement:
                        // use the same clean construction as `Palette::primary`
                        // (one h, one px, one label child, no morph wrapper).
                        shell
                            .h(dp(33.))
                            .px(dp(14.))
                            .child(install_label)
                            .flex_shrink_0()
                            .into_any_element()
                    } else {
                        p.morph(install_morph_id, shell, install_label, p.bg)
                            .pad_x(14.)
                            .busy(installed)
                            .into_any_element()
                    }
                })
            },
        )
    }
    pub(crate) fn market_preview_layer(&self, w: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        let detail = self.packs.market.detail.as_ref()?;
        let p = self.p;
        let item = &detail.summary;
        let layer = &self.motion.preview;
        let origin = self.packs.market.detail_origin.unwrap_or_else(|| {
            let vp = w.viewport_size();
            point(vp.width * 0.5, vp.height * 0.5)
        });
        // These controls used to be wrapped in the delayed PreviewButtons motion
        // element. That element is intentionally occluded while the preview
        // transition is running; on Linux/GPUI it could remain in that state
        // (especially after a scaled window resize), leaving the detail view
        // without usable controls. Controls must be available immediately and
        // must participate in the panel layout, not the preview animation.
        let close_btn = p
            .tool("back-market", "chevLeft", self.t("common.close"))
            .flex_shrink_0()
            .on_press(self.click(cx, |s, _, cx| {
                s.packs.market.detail = None;
                cx.notify();
            }));
        let actions = self
            .item_actions("preview", item, true, cx)
            .flex_shrink_0();
        let panel = col()
            .id("market-preview-panel")
            .occlude()
            .w(dp(780.))
            .max_w(relative(0.92))
            .h(relative(0.84))
            .max_h(dp(720.))
            .min_h(dp(320.))
            .rounded(dp(24.))
            .p(dp(22.))
            .gap(dp(16.))
            .bg(p.bg)
            .border_1()
            .border_color(p.line)
            .shadow_xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                // Fixed header bar: the title column may wrap, but it can never
                // push the close/actions row out of the panel or shrink it away.
                row()
                    .w_full()
                    .flex_shrink_0()
                    // Vertically centered: the close button, author avatar and
                    // action buttons sit on the header's cross axis center
                    // instead of hugging the top edge. The unopened market
                    // cards keep their original alignment untouched.
                    .items_center()
                    .gap(dp(10.))
                    .child(close_btn)
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(dp(4.))
                            .child(
                                row()
                                    .gap(dp(6.))
                                    .child(self.github_avatar(&item.author_login, 20.))
                                    .child(
                                        label(
                                            format!("@{} · v{}", item.author_login, item.version),
                                            12.,
                                            p.muted,
                                        )
                                        .font_weight(FontWeight::MEDIUM),
                                    ),
                            )
                            .child(
                                label(item.name.clone(), 20., p.ink)
                                    .font_weight(FontWeight::BOLD)
                                    .truncate(),
                            )
                            .child(
                                paragraph(item.description.clone(), 13., p.secondary)
                                    .line_clamp(2),
                            ),
                    )
                    .child(actions),
            )
            .child(
                p.card()
                    .id("market-detail")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(paragraph(detail.prompt.clone(), 14., p.text)),
            );
        Some(
            row()
                .id("market-preview-backdrop")
                .map(crate::access::modal)
                .absolute()
                .inset_0()
                .size_full()
                .occlude()
                .justify_center()
                .on_click(self.click(cx, |s, _, cx| {
                    s.packs.market.detail = None;
                    cx.notify();
                }))
                .child(layer.scrim(
                    black().opacity(if p.dark { 0.48 } else { 0.26 }),
                    w,
                ))
                .child(layer.panel.show(
                    ("market-preview", &item.id),
                    crate::motion::Effect::Preview(f32::from(origin.x), f32::from(origin.y)),
                    panel,
                    w,
                ))
                .into_any_element(),
        )
    }
    pub fn marketplace(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.p;
        let search = self.input_search("search", self.t("marketplace.searchPlaceholder"), w, cx);
        if self.packs.market.signed_in {
            let me = self.prefs.marketplace_dev_login.clone();
            self.prefetch_avatar(&me, None, cx);
        }
        let segments = p.segments();
        let m = &self.packs.market;
        let login_btn = if m.signed_in {
            let login = self.prefs.marketplace_dev_login.trim().to_string();
            let text: SharedString = if login.is_empty() {
                self.t("settings.marketplace.github.signedIn")
            } else {
                format!("@{login}").into()
            };
            p.control("login")
                .h(dp(33.))
                .px(dp(10.))
                .gap(dp(7.))
                .bg(p.surface)
                .border_1()
                .border_color(p.line)
                .when(!login.is_empty(), |d| d.child(self.github_avatar(&login, 20.)))
                .child(label(text, 13., p.ink).font_weight(FontWeight::MEDIUM))
                .on_press(self.click(cx, |s, w, cx| s.sign_in(w, cx)))
        } else {
            p.button("login", self.t("marketplace.oauth.loginBtn"))
                .on_press(self.click(cx, |s, w, cx| s.sign_in(w, cx)))
        };
        let mut page = col()
            .size_full()
            .gap(dp(19.))
            .child(
                row()
                    .gap(dp(8.))
                    .child(p.heading(
                        self.t("marketplace.kicker"),
                        self.t("marketplace.title"),
                        self.t("marketplace.desc"),
                    ))
                    .child(login_btn)
                    .child(
                        p.primary("upload", self.t("marketplace.uploadBtn"))
                            .on_press(self.click(cx, |s, w, cx| s.publish("", None, w, cx))),
                    ),
            )
            .child(
                row()
                    .gap(dp(9.))
                    .child(div().flex_1().child(search))
                    .child(
                        segments.track().children(
                            [
                                "marketplace.sortPopular",
                                "marketplace.sortNew",
                                "marketplace.sortLiked",
                                "marketplace.myPacks.buttonLabel",
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(i, key)| {
                                segments
                                    .item(key, self.t(key), m.tab == i)
                                    .on_press(self.click(cx, move |s, _, cx| {
                                        s.packs.market.tab = i;
                                        s.packs.market.items.clear();
                                        s.market_load(cx);
                                    }))
                            }),
                        ),
                    )
                    .child(
                        p.tool("refresh", "refresh", self.t("common.refresh"))
                            .on_press(self.click(cx, |s, _, cx| s.market_load(cx))),
                    ),
            );
        let columns: u16 = if self.prefs.stacked_row_layout || self.size.width < 820. {
            1
        } else if self.size.width < 1140. {
            2
        } else {
            3
        };
        if m.items.is_empty() {
            if m.loading && m.error.is_none() {
                return page.child(
                    div().flex_1().child(crate::skeleton::card_grid(
                        "market-skel",
                        p,
                        columns as usize,
                        (columns as usize) * 2,
                        204.,
                    )),
                );
            }
            if let Some(raw) = &m.error {
                return page.child(self.empty_failed(
                    "market-failed",
                    EmptySize::Page,
                    ErrorScope::Marketplace,
                    raw,
                    m.loading,
                    self.click(cx, |s, _, cx| s.market_load(cx)),
                ));
            }
            if m.tab >= 2 && !m.signed_in {
                let (title, desc) = if m.tab == 3 {
                    (
                        self.t("emptyStates.noAccess.myPacksTitle"),
                        self.t("emptyStates.noAccess.myPacksDesc"),
                    )
                } else {
                    (
                        self.t("emptyStates.noAccess.marketplaceLikedSignInTitle"),
                        self.t("emptyStates.noAccess.marketplaceLikedSignInDesc"),
                    )
                };
                return page.child(
                    self.empty_state(
                        if m.tab == 3 {
                            "market-locked-mine"
                        } else {
                            "market-locked-liked"
                        },
                        EmptySize::Page,
                        EmptyKind::NoAccess,
                        title,
                    )
                    .description(desc)
                    .wireframe(Wireframe::LockedPacks)
                    .primary(EmptyAction::new(
                        "market-signin",
                        self.t("emptyStates.noAccess.signInGithub"),
                        self.click(cx, |s, w, cx| s.sign_in(w, cx)),
                    ))
                    .secondary(EmptyAction::new(
                        "market-back-popular",
                        self.t("emptyStates.noAccess.backToMarketplace"),
                        self.click(cx, |s, _, cx| {
                            s.packs.market.tab = 0;
                            s.packs.market.items.clear();
                            s.market_load(cx);
                        }),
                    )),
                );
            }
            let query = self.input_value("search", cx);
            let trimmed = query.trim();
            if !trimmed.is_empty() {
                return page.child(
                    self.empty_state(
                        "market-no-results",
                        EmptySize::Page,
                        EmptyKind::NoResults,
                        self.lang.fmt(
                            "emptyStates.noResults.marketplaceTitle",
                            &[("query", trimmed.to_owned())],
                        ),
                    )
                    .description(self.t("emptyStates.noResults.marketplaceDesc"))
                    .wireframe(Wireframe::NoResults)
                    .primary(EmptyAction::new(
                        "clear-market-search",
                        self.t("emptyStates.clearSearch"),
                        self.click(cx, |s, _, cx| {
                            s.reset_input("search");
                            s.market_load(cx);
                        }),
                    )),
                );
            }
            if m.tab == 3 {
                return page.child(
                    self.empty_state(
                        "market-mine-empty",
                        EmptySize::Page,
                        EmptyKind::FirstUse,
                        self.t("emptyStates.firstUse.myPacksTitle"),
                    )
                    .description(self.t("emptyStates.firstUse.myPacksDesc"))
                    .icon("cloud-upload")
                    .primary(EmptyAction::new(
                        "upload-first-pack",
                        self.t("emptyStates.firstUse.myPacksUpload"),
                        self.click(cx, |s, w, cx| s.publish("", None, w, cx)),
                    )),
                );
            }
            if m.tab == 2 {
                return page.child(
                    self.empty_state(
                        "market-liked-empty",
                        EmptySize::Page,
                        EmptyKind::FirstUse,
                        self.t("emptyStates.firstUse.marketplaceLikedTitle"),
                    )
                    .description(self.t("emptyStates.firstUse.marketplaceLikedDesc"))
                    .icon("heart")
                    .primary(EmptyAction::new(
                        "browse-popular",
                        self.t("emptyStates.firstUse.marketplaceBrowsePopular"),
                        self.click(cx, |s, _, cx| {
                            s.packs.market.tab = 0;
                            s.packs.market.items.clear();
                            s.market_load(cx);
                        }),
                    )),
                );
            }
            return page.child(
                self.empty_state(
                    "market-catalog-empty",
                    EmptySize::Page,
                    EmptyKind::FirstUse,
                    self.t("emptyStates.firstUse.marketplaceCatalogTitle"),
                )
                .description(self.t("emptyStates.firstUse.marketplaceCatalogDesc"))
                .icon("sparkles")
                .primary(
                    EmptyAction::new(
                        "refresh-catalog",
                        self.t("common.refresh"),
                        self.click(cx, |s, _, cx| s.market_load(cx)),
                    )
                    .style(ActionStyle::Secondary),
                ),
            );
        }
        if let Some(raw) = &m.error {
            page = page.child(self.empty_failed(
                "market-refresh-failed",
                EmptySize::Card,
                ErrorScope::Marketplace,
                raw,
                m.loading,
                self.click(cx, |s, _, cx| s.market_load(cx)),
            ));
        }
        let elapsed = m.loaded_at.elapsed().as_secs_f32() * 1000.;
        let grid = div()
            .grid()
            .grid_cols(columns)
            .w_full()
            .gap(dp(14.))
            .children(m.items.iter().enumerate().map(|(idx, item)| {
                let id = item.id.clone();
                let top = col()
                    .w_full()
                    .min_w_0()
                    .gap(dp(8.))
                    .overflow_hidden()
                    .child(
                        label(item.name.clone(), 16., p.ink)
                            .font_weight(FontWeight::SEMIBOLD)
                            .min_w_0()
                            .truncate(),
                    )
                    .child(
                        row()
                            .gap(dp(6.))
                            .min_w_0()
                            .child(self.github_avatar(&item.author_login, 20.))
                            .child(
                                label(
                                    format!("@{} · v{}", item.author_login, item.version),
                                    12.,
                                    p.muted,
                                )
                                .min_w_0()
                                .truncate(),
                            ),
                    )
                    .child(
                        col()
                            .w_full()
                            .min_w_0()
                            .h(dp(60.))
                            .overflow_hidden()
                            .child(
                                paragraph(item.description.clone(), 13., p.text)
                                    .line_height(dp(20.))
                                    .flex_shrink_0(),
                            ),
                    );
                let card = p
                    .card()
                    .id(("market-item", idx))
                    .w_full()
                    .h(dp(204.))
                    .min_w_0()
                    .justify_between()
                    .overflow_hidden()
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.surface))
                    .child(top)
                    .child(
                        row()
                            .flex_shrink_0()
                            .gap(dp(6.))
                            .justify_between()
                            .child(
                                label(format!("↓ {}", item.download_count), 12., p.muted)
                                    .flex_shrink_0(),
                            )
                            .child(self.item_actions("card", item, false, cx)),
                    )
                    .on_press(self.click(cx, move |s, _, cx| s.marketplace_detail(&id, cx)));
                crate::motion::stagger(idx, elapsed, w, card)
            }));
        page.child(
            div()
                .id("market-list")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .child(grid),
        )
    }
}
