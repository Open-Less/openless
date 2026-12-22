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
    loaded: bool,
    error: Option<SharedString>,
    pub(crate) items: Vec<Item>,
    my_packs: Vec<Item>,
    liked: HashSet<String>,
    mine: HashMap<String, String>,
    data_rev: u64,
    view_key: Option<(u64, usize, usize, usize, String)>,
    view: Vec<Item>,
    pub(crate) detail: Option<MarketplaceDetail>,
    detail_cache: HashMap<String, MarketplaceDetail>,
    detail_loading: bool,
    detail_error: Option<SharedString>,
    pub(crate) detail_origin: Option<Point<Pixels>>,
    pub(crate) loaded_at: Instant,
    last_login: Option<String>,
    last_fetch_at: Option<Instant>,
    like_seq: HashMap<String, u64>,
    installing: Option<String>,
    pub(super) signed_in: bool,
    authorizing: bool,
    flow: Option<OAuthDeviceFlow>,
    auth_error: Option<SharedString>,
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
            loaded: false,
            error: None,
            items: Vec::new(),
            my_packs: Vec::new(),
            liked: HashSet::new(),
            mine: HashMap::new(),
            data_rev: 0,
            view_key: None,
            view: Vec::new(),
            detail: None,
            detail_cache: HashMap::new(),
            detail_loading: false,
            detail_error: None,
            detail_origin: None,
            loaded_at: Instant::now(),
            last_login: None,
            last_fetch_at: None,
            like_seq: HashMap::new(),
            installing: None,
            signed_in: false,
            authorizing: false,
            flow: None,
            auth_error: None,
            auth_generation: 0,
            upload: None,
        }
    }
}

fn matches_market_query(item: &Item, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    item.name.to_lowercase().contains(needle)
        || item.description.to_lowercase().contains(needle)
        || item.author_login.to_lowercase().contains(needle)
        || item.tags.iter().any(|t| t.to_lowercase().contains(needle))
}

fn recency_key(item: &Item) -> &str {
    if !item.published_at.is_empty() {
        item.published_at.as_str()
    } else {
        item.updated_at.as_str()
    }
}

fn build_market_view(
    tab: usize,
    signed_in: bool,
    items: &[Item],
    my_packs: &[Item],
    liked: &HashSet<String>,
    query: &str,
) -> Vec<Item> {
    let needle = query.trim().to_lowercase();
    match tab {
        // Tab 0: Popular (preserve server popularity order)
        0 => items
            .iter()
            .filter(|item| matches_market_query(item, &needle))
            .cloned()
            .collect(),
        // Tab 1: Newest (sort locally by published_at / updated_at descending)
        1 => {
            let mut out: Vec<Item> = items
                .iter()
                .filter(|item| matches_market_query(item, &needle))
                .cloned()
                .collect();
            out.sort_by(|a, b| {
                recency_key(b)
                    .cmp(recency_key(a))
                    .then_with(|| b.updated_at.cmp(&a.updated_at))
                    .then_with(|| a.id.cmp(&b.id))
            });
            out
        }
        // Tab 2: Liked (filter locally against already-fetched catalog + my_packs)
        2 => {
            if !signed_in {
                return Vec::new();
            }
            let mut seen = HashSet::new();
            let mut out = Vec::new();
            for item in items.iter().chain(my_packs.iter()) {
                if liked.contains(&item.id)
                    && seen.insert(item.id.as_str())
                    && matches_market_query(item, &needle)
                {
                    out.push(item.clone());
                }
            }
            out
        }
        // Tab 3: My published packs (filter locally against already-fetched my_packs)
        _ => {
            if !signed_in {
                return Vec::new();
            }
            let mut out: Vec<Item> = my_packs
                .iter()
                .filter(|item| matches_market_query(item, &needle))
                .cloned()
                .collect();
            out.sort_by(|a, b| {
                b.updated_at
                    .cmp(&a.updated_at)
                    .then_with(|| recency_key(b).cmp(recency_key(a)))
                    .then_with(|| a.id.cmp(&b.id))
            });
            out
        }
    }
}

impl Market {
    fn invalidate_view(&mut self) {
        self.data_rev = self.data_rev.wrapping_add(1);
        self.view_key = None;
    }

    fn sync_view(&mut self, query: &str) {
        let trimmed = query.trim();
        let needs_rebuild = match &self.view_key {
            Some((rev, items_len, mine_len, tab, cached_q)) => {
                *rev != self.data_rev
                    || *items_len != self.items.len()
                    || *mine_len != self.my_packs.len()
                    || *tab != self.tab
                    || cached_q.as_str() != trimmed
            }
            None => true,
        };
        if needs_rebuild {
            self.view = build_market_view(
                self.tab,
                self.signed_in,
                &self.items,
                &self.my_packs,
                &self.liked,
                trimmed,
            );
            self.view_key = Some((
                self.data_rev,
                self.items.len(),
                self.my_packs.len(),
                self.tab,
                trimmed.to_owned(),
            ));
        }
    }

    fn has_cached_data(&self) -> bool {
        self.loaded || !self.items.is_empty() || !self.my_packs.is_empty()
    }

    pub(crate) fn close_detail(&mut self) {
        self.detail_request += 1;
        self.detail = None;
        self.detail_loading = false;
        self.detail_error = None;
    }

    fn find_summary(&self, id: &str) -> Option<&Item> {
        self.view
            .iter()
            .chain(self.items.iter())
            .chain(self.my_packs.iter())
            .find(|item| item.id == id)
    }

    fn open_detail_optimistic(&mut self, id: &str) -> Option<String> {
        let summary = self.find_summary(id).cloned();
        self.detail_error = None;
        if let Some(mut cached) = self.detail_cache.get(id).cloned() {
            if let Some(latest) = summary {
                cached.summary = latest;
            }
            let author = cached.summary.author_login.clone();
            self.detail = Some(cached);
            self.detail_loading = false;
            return Some(author);
        }
        if let Some(summary) = summary {
            let author = summary.author_login.clone();
            let state = self.mine.get(id).cloned().unwrap_or_default();
            self.detail = Some(MarketplaceDetail {
                summary,
                prompt: String::new(),
                state,
            });
            self.detail_loading = true;
            return Some(author);
        }
        self.detail_loading = true;
        None
    }
}

impl Workspace {
    pub fn market_search(&mut self, cx: &mut Context<Self>) {
        self.packs.market.invalidate_view();
        if !self.packs.market.has_cached_data() && !self.packs.market.loading {
            self.market_load(cx);
            return;
        }
        cx.notify();
    }
    pub(crate) fn market_on_focus(&mut self, cx: &mut Context<Self>) {
        let m = &self.packs.market;
        if m.loading || m.authorizing {
            return;
        }
        let current_login = self.prefs.marketplace_dev_login.trim();
        let login_changed = m.last_login.as_deref() != Some(current_login);
        let cooldown = if m.error.is_some() { 15 } else { 60 };
        let stale = !m.loaded
            || m.last_fetch_at
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(cooldown));
        if login_changed || stale {
            self.market_load(cx);
        }
    }
    pub fn market_load(&mut self, cx: &mut Context<Self>) {
        let req_login = self.prefs.marketplace_dev_login.trim().to_string();
        let m = &mut self.packs.market;
        m.request += 1;
        m.loading = true;
        m.error = None;
        m.last_login = Some(req_login);
        m.last_fetch_at = Some(Instant::now());
        let seq = m.request;
        let service = self.desktop.core.services().marketplace.clone();
        cx.notify();
        self.work(
            cx,
            async move {
                let search = MarketplaceQuery {
                    query: None,
                    sort: Some("popular".into()),
                    limit: Some(50),
                };
                let (items, auth) = tokio::join!(service.list(search), service.auth_status());
                let signed = auth.ok().map(|s| s.signed_in);
                let items = items?;
                let (liked, own_packs) = if signed == Some(true) {
                    let (likes_res, mine_res) =
                        tokio::join!(service.my_likes(), service.my_packs());
                    let liked = likes_res
                        .ok()
                        .map(|ids| ids.into_iter().collect::<HashSet<_>>());
                    let own_packs = mine_res.ok().map(|remotes| {
                        let mut my_packs = Vec::with_capacity(remotes.len());
                        let mut own = HashMap::with_capacity(remotes.len());
                        for remote in remotes {
                            own.insert(remote.summary.id.clone(), remote.state);
                            my_packs.push(remote.summary);
                        }
                        (my_packs, own)
                    });
                    (liked, own_packs)
                } else {
                    (None, None)
                };
                Ok((items, signed, liked, own_packs))
            },
            move |s, result, cx| {
                let m = &mut s.packs.market;
                if m.request != seq {
                    return;
                }
                let was_loaded = m.has_cached_data();
                m.loading = false;
                match result {
                    Ok((items, signed, liked, own_packs)) => {
                        m.items = items;
                        match signed {
                            Some(true) => {
                                m.signed_in = true;
                                if let Some(liked) = liked {
                                    m.liked = liked;
                                }
                                if let Some((my_packs, own)) = own_packs {
                                    m.my_packs = my_packs;
                                    m.mine = own;
                                }
                            }
                            Some(false) => {
                                m.signed_in = false;
                                m.liked.clear();
                                m.my_packs.clear();
                                m.mine.clear();
                            }
                            None => {}
                        }
                        let authors: Vec<String> = m
                            .items
                            .iter()
                            .chain(m.my_packs.iter())
                            .map(|item| item.author_login.clone())
                            .collect();
                        let signed_in = m.signed_in;
                        m.loaded = true;
                        m.error = None;
                        m.invalidate_view();
                        if !was_loaded {
                            m.loaded_at = Instant::now();
                        }
                        for author in authors {
                            s.prefetch_avatar(&author, None, cx);
                        }
                        if signed_in {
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
        let same_open = self
            .packs
            .market
            .detail
            .as_ref()
            .is_some_and(|d| d.summary.id == id);
        let m = &mut self.packs.market;
        if !same_open {
            m.detail_origin = origin;
        }
        m.detail_request += 1;
        let seq = m.detail_request;
        let author = m.open_detail_optimistic(id);
        let key = id.to_owned();
        let service = self.desktop.core.services().marketplace.clone();
        if let Some(author) = author {
            self.prefetch_avatar(&author, None, cx);
        }
        cx.notify();
        self.work(
            cx,
            async move { Ok(service.detail(key).await?) },
            move |s, result, cx| {
                if seq != s.packs.market.detail_request || s.page != Page::Marketplace {
                    return;
                }
                s.packs.market.detail_loading = false;
                match result {
                    Ok(details) => {
                        let author = details.summary.author_login.clone();
                        s.packs
                            .market
                            .detail_cache
                            .insert(details.summary.id.clone(), details.clone());
                        s.packs.market.detail_error = None;
                        s.packs.market.detail = Some(details);
                        s.prefetch_avatar(&author, None, cx);
                    }
                    Err(e) => {
                        let raw = e.to_string();
                        if s.packs
                            .market
                            .detail
                            .as_ref()
                            .is_some_and(|d| d.prompt.is_empty())
                        {
                            s.packs.market.detail_error = Some(raw.into());
                        } else if s.packs.market.detail.is_none() {
                            s.toast(
                                s.lang.fmt("marketplace.errors.detail", &[("err", raw)]),
                                true,
                                cx,
                            );
                        }
                    }
                }
            },
        );
    }
    fn install(&mut self, id: String, cx: &mut Context<Self>) {
        if self.packs.market.installing.is_some() {
            return;
        }
        let item_name = self
            .packs
            .market
            .items
            .iter()
            .chain(self.packs.market.my_packs.iter())
            .find(|i| i.id == id)
            .map(|i| i.name.clone())
            .unwrap_or_else(|| id.clone());
        self.packs.market.installing = Some(id.clone());
        let progress_id = self.start_progress_toast(
            self.lang
                .fmt("desktop.installingPack", &[("name", item_name.clone())]),
            cx,
        );
        cx.notify();
        let service = self.desktop.core.services().marketplace.clone();
        let retry_id = id.clone();
        self.work(
            cx,
            async move { Ok(service.install(id).await?) },
            move |s, result, cx| {
                s.packs.market.installing = None;
                match result {
                    Ok(pack) => {
                        let pack_id = pack.id.clone();
                        let msg = s.lang.fmt("marketplace.installed", &[("name", pack.name)]);
                        let use_now = crate::toast::ToastAction {
                            label: s.t("desktop.useNow"),
                            callback: std::rc::Rc::new(move |s, _, cx| {
                                s.activate_style(pack_id.clone(), cx);
                            }),
                        };
                        let on_market = s.page == Page::Marketplace;
                        let morphed = s.finish_progress_toast(
                            progress_id,
                            msg.clone(),
                            crate::toast::ToastTone::Done,
                            Some(use_now.clone()),
                            cx,
                        );
                        if !on_market || !morphed {
                            let spec = crate::notifications::NotificationSpec::new(
                                msg,
                                SharedString::default(),
                                crate::notifications::NotifKind::Success,
                            )
                            .action(crate::notifications::NotifAction::primary(
                                use_now.label,
                                use_now.callback,
                            ));
                            s.notify(spec, cx);
                        }
                        s.reload(cx);
                    }
                    Err(err) => {
                        let msg = s
                            .lang
                            .fmt("marketplace.errors.install", &[("err", err.to_string())]);
                        let retry = crate::toast::ToastAction {
                            label: s.t("emptyStates.tryAgain"),
                            callback: std::rc::Rc::new(move |s, _, cx| {
                                s.install(retry_id.clone(), cx);
                            }),
                        };
                        let morphed = s.finish_progress_toast(
                            progress_id,
                            msg.clone(),
                            crate::toast::ToastTone::Error,
                            Some(retry.clone()),
                            cx,
                        );
                        if s.page != Page::Marketplace || !morphed {
                            let spec = crate::notifications::NotificationSpec::new(
                                s.t("marketplace.installBtn"),
                                msg,
                                crate::notifications::NotifKind::Error,
                            )
                            .action(crate::notifications::NotifAction::primary(
                                retry.label,
                                retry.callback,
                            ));
                            s.notify(spec, cx);
                        }
                    }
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
        let req_login = self.prefs.marketplace_dev_login.trim().to_string();
        let seq = {
            let entry = self
                .packs
                .market
                .like_seq
                .entry(target.clone())
                .or_insert(0);
            *entry = entry.wrapping_add(1);
            *entry
        };
        self.work(
            cx,
            async move { Ok(service.toggle_like(id).await?) },
            move |s, result, cx| {
                if s.packs.market.like_seq.get(&target).copied() != Some(seq)
                    || s.prefs.marketplace_dev_login.trim() != req_login
                {
                    return;
                }
                match result {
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
                        if let Some(cached) = m.detail_cache.get_mut(&target) {
                            cached.summary.like_count = value.like_count;
                        }
                        for row in m.items.iter_mut().chain(m.my_packs.iter_mut()) {
                            if row.id == target {
                                row.like_count = value.like_count;
                            }
                        }
                        m.invalidate_view();
                    }
                    Err(err) => s.toast(
                        s.lang
                            .fmt("marketplace.errors.like", &[("err", err.to_string())]),
                        true,
                        cx,
                    ),
                }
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
            crate::actions::DialogSpec::new(
                self.t("marketplace.oauth.title"),
                "",
                self.t("marketplace.oauth.openBrowserBtn"),
            ),
            w,
            cx,
            |s, _, w, cx| {
                if let Some(flow) = &s.packs.market.flow
                    && flow.verification_uri.starts_with("https://")
                {
                    cx.open_url(&flow.verification_uri);
                } else if s.packs.market.auth_error.is_some() {
                    s.confirmed(cx);
                    s.sign_in(w, cx);
                }
            },
        );
        self.packs.market.auth_error = None;
        let serial = self.modal_id();
        self.dialog_content(|s, cx| {
            let p = s.p;
            let inner = if let Some(err) = s.packs.market.auth_error.clone() {
                col()
                    .gap(dp(12.))
                    .child(paragraph(err, 13., p.red))
                    .child(
                        row().child(
                            p.button("oauth-regenerate", s.t("desktop.regenerateCode"))
                                .on_press(s.click(cx, |s, w, cx| {
                                    s.confirmed(cx);
                                    s.sign_in(w, cx);
                                })),
                        ),
                    )
            } else if let Some(flow) = &s.packs.market.flow {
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
                            .p(dp(16.))
                            .rounded(radius::inner(radius::DIALOG, 20.))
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
                col()
                    .gap(dp(12.))
                    .child(label(s.t("marketplace.oauth.generating"), 13., p.muted))
                    .child(
                        row()
                            .h(dp(64.))
                            .p(dp(16.))
                            .rounded(radius::inner(radius::DIALOG, 20.))
                            .bg(p.surface)
                            .child(crate::skeleton::document_lines("oauth-flow-skel", p, 1)),
                    )
                    .child(crate::skeleton::document_lines("oauth-wait-skel", p, 1))
            };
            col().min_h(dp(156.)).justify_between().child(inner)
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
                        if s.packs.market.auth_generation != epoch {
                            return;
                        }
                        s.packs.market.authorizing = false;
                        if serial == s.modal_id() && s.has_dialog() {
                            s.packs.market.auth_error = Some(err.to_string().into());
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            let mut interval = flow.interval_secs.max(1);
            let end =
                std::time::Instant::now() + Duration::from_secs(flow.expires_in_secs.min(3600));
            let id = flow.flow_id.clone();
            let Ok((active, service)) = view.update(cx, |s, cx| {
                let stale = s.packs.market.auth_generation != epoch;
                let closed = s.modal_id() != serial || !s.has_dialog();
                if !stale && closed {
                    s.packs.market.authorizing = false;
                    s.packs.market.flow = None;
                }
                let active = !stale && !closed;
                if active {
                    s.packs.market.flow = Some(flow);
                    cx.notify();
                }
                (active, s.desktop.core.services().marketplace.clone())
            }) else {
                return;
            };
            if !active {
                let _ = tokio::spawn(service.cancel_device_flow(Some(id))).await;
                return;
            }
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
                        message: "__EXPIRED__".into(),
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
                            match response {
                                OAuthPollResult::Authorized { login } => {
                                    s.confirmed(cx);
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
                                OAuthPollResult::Error { message } => {
                                    let text = if message == "__EXPIRED__" {
                                        s.t("desktop.oauthExpired")
                                    } else {
                                        message.into()
                                    };
                                    s.packs.market.auth_error = Some(text);
                                    cx.notify();
                                }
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
            self.toast_action(
                self.t("marketplace.uploadNoLocal"),
                self.t("desktop.newPackAction"),
                std::rc::Rc::new(|s, w, cx| {
                    s.go(Page::Styles, cx);
                    s.edit_style(None, w, cx);
                }),
                cx,
            );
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
            crate::actions::DialogSpec::new(
                self.t("marketplace.uploadTitle"),
                self.lang.fmt("marketplace.uploadHint", &[("login", login)]),
                self.t("marketplace.upload.confirmBtn"),
            ),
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
                            .px(dp(12.))
                            .h(dp(38.))
                            .gap(dp(8.))
                            .rounded(radius::inner(radius::DIALOG, 20.))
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
                let removed = id.clone();
                s.save_dialog(
                    cx,
                    async move { Ok(service.delete(id).await?) },
                    move |s, _, cx| {
                        s.packs.market.detail_cache.remove(&removed);
                        s.packs.market.close_detail();
                        s.market_load(cx);
                        s.toast(s.t("marketplace.detail.withdrawSuccess"), false, cx);
                    },
                );
            },
        );
    }

    fn item_actions(&self, scope: &'static str, item: &Item, cx: &Context<Self>) -> Div {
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
                let compact = scope == "card";
                d.child(
                    p.button(scoped("withdraw"), self.t("marketplace.detail.withdrawBtn"))
                        .when(compact, |d| d.px(dp(9.)).max_w(dp(92.)).overflow_hidden())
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
                    .when(compact, |d| d.px(dp(10.)).max_w(dp(110.)).overflow_hidden())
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
                let install_name = self.t(if installed {
                    "marketplace.installingBtn"
                } else {
                    "marketplace.installBtn"
                });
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
                                .min_w(dp(32.))
                                .justify_end()
                                .flex_shrink_0(),
                        )
                        .on_press(self.click(cx, move |s, w, cx| s.like(like.clone(), w, cx))),
                )
                .child(
                    p.tool(download_id, "download", self.t("marketplace.downloadZipBtn"))
                        .on_press(self.click(cx, move |s, _, cx| s.download(zip.clone(), cx))),
                )
                .child(
                    p.morph(
                        install_morph_id,
                        p.solid(install_btn_id, p.ink)
                            .named(install_name)
                            .when_else(
                                installed,
                                |d| d.opacity(0.6).cursor_default(),
                                |d| {
                                    d.on_press(self.click(cx, move |s, _, cx| {
                                        s.install(install.clone(), cx)
                                    }))
                                },
                            ),
                        install_label,
                        p.bg,
                    )
                    .pad_x(14.)
                    .busy(installed),
                )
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
        let close_btn = self.motion.preview_close.show(
            ("market-close", &item.id),
            crate::motion::Effect::PreviewButtons,
            p.tool("back-market", "chevLeft", self.t("common.close"))
                .on_press(self.click(cx, |s, _, cx| {
                    s.packs.market.close_detail();
                    cx.notify();
                })),
            w,
        );
        let actions = self.motion.preview_actions.show(
            ("market-actions", &item.id),
            crate::motion::Effect::PreviewButtons,
            self.item_actions("preview", item, cx),
            w,
        );
        let panel = col()
            .id("market-preview-panel")
            .occlude()
            .w(dp(780.))
            .max_w(relative(0.92))
            .h(relative(0.84))
            .max_h(dp(720.))
            .rounded(radius::dialog())
            .p(dp(20.))
            .gap(dp(16.))
            .bg(p.bg)
            .border_1()
            .border_color(p.line)
            .shadow_xl()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                row()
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
                                        p.numeric(
                                            format!("@{} · v{}", item.author_login, item.version),
                                            12.,
                                            p.muted,
                                        )
                                        .min_w_0()
                                        .truncate()
                                        .font_weight(FontWeight::MEDIUM),
                                    ),
                            )
                            .child(
                                p.truncated(item.name.clone(), 20., FontWeight::BOLD, p.ink),
                            )
                            .child(paragraph(item.description.clone(), 13., p.secondary)),
                    )
                    .child(actions),
            )
            .child(
                p.card()
                    .id("market-detail")
                    .rounded(radius::inner(radius::DIALOG, 20.))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        if detail.prompt.is_empty() && self.packs.market.detail_loading {
                            let lines = crate::skeleton::fill_rows(
                                (self.size.height * 0.84 - 190.).clamp(240., 520.),
                                26.,
                                10,
                                24,
                            );
                            crate::skeleton::document_lines("market-detail-skel", p, lines)
                                .into_any_element()
                        } else if detail.prompt.is_empty()
                            && let Some(raw) = &self.packs.market.detail_error
                        {
                            let retry_id = item.id.clone();
                            self.empty_failed(
                                "market-detail-failed",
                                EmptySize::Card,
                                ErrorScope::Marketplace,
                                raw,
                                self.packs.market.detail_loading,
                                self.click(cx, move |s, _, cx| s.marketplace_detail(&retry_id, cx)),
                            )
                            .into_any_element()
                        } else {
                            paragraph(detail.prompt.clone(), 14., p.text).into_any_element()
                        },
                    ),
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
                    s.packs.market.close_detail();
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
        {
            let current_login = self.prefs.marketplace_dev_login.trim().to_string();
            let m = &self.packs.market;
            let needs_initial = !m.loaded && !m.loading && m.error.is_none();
            let login_changed = !m.loading
                && !m.authorizing
                && m.last_login.is_some()
                && m.last_login.as_deref() != Some(current_login.as_str());
            if needs_initial || login_changed {
                let view = cx.weak_entity();
                w.defer(cx, move |_, cx| {
                    let _ = view.update(cx, |s, cx| {
                        if s.page != Page::Marketplace {
                            return;
                        }
                        let current_login = s.prefs.marketplace_dev_login.trim();
                        let m = &s.packs.market;
                        let needs_initial = !m.loaded && !m.loading && m.error.is_none();
                        let login_changed = !m.loading
                            && !m.authorizing
                            && m.last_login.is_some()
                            && m.last_login.as_deref() != Some(current_login);
                        if needs_initial || login_changed {
                            s.market_load(cx);
                        }
                    });
                });
            }
        }
        let p = self.p;
        let query = self.input_value("search", cx);
        self.packs.market.sync_view(&query);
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
                .min_w(dp(108.))
                .max_w(dp(168.))
                .px(dp(10.))
                .gap(dp(7.))
                .bg(p.surface)
                .border_1()
                .border_color(p.line)
                .overflow_hidden()
                .when(!login.is_empty(), |d| d.child(self.github_avatar(&login, 20.)))
                .child(
                    label(text, 13., p.ink)
                        .font_weight(FontWeight::MEDIUM)
                        .min_w_0()
                        .truncate(),
                )
                .on_press(self.click(cx, |s, w, cx| s.sign_in(w, cx)))
        } else {
            p.button("login", self.t("marketplace.oauth.loginBtn"))
                .min_w(dp(108.))
                .max_w(dp(168.))
                .border_1()
                .border_color(transparent_black())
                .on_press(self.click(cx, |s, w, cx| s.sign_in(w, cx)))
        };
        let page = col()
            .size_full()
            .gap(dp(19.))
            .child(
                row()
                    .gap(dp(8.))
                    .child(
                        p.heading(
                            self.t("marketplace.kicker"),
                            self.t("marketplace.title"),
                            self.t("marketplace.desc"),
                        )
                        .min_w(dp(260.)),
                    )
                    .child(login_btn)
                    .child(
                        p.primary("upload", self.t("marketplace.uploadBtn"))
                            .on_press(self.click(cx, |s, w, cx| s.publish("", None, w, cx))),
                    ),
            )
            .child(
                row()
                    .gap(dp(8.))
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
                                        if s.packs.market.tab != i {
                                            s.packs.market.tab = i;
                                            s.packs.market.invalidate_view();
                                            cx.notify();
                                        }
                                    }))
                            }),
                        ),
                    ),
            );
        let columns: u16 = if self.prefs.stacked_row_layout || self.size.width < 820. {
            1
        } else if self.size.width < 1140. {
            2
        } else {
            3
        };
        let refresh_error = m.has_cached_data().then_some(m.error.as_ref()).flatten().map(|raw| {
            div().pb(dp(19.)).child(self.empty_failed(
                "market-refresh-failed",
                EmptySize::Card,
                ErrorScope::Marketplace,
                raw,
                m.loading,
                self.click(cx, |s, _, cx| s.market_load(cx)),
            ))
        });
        let content: AnyElement = if m.view.is_empty() {
            if !m.has_cached_data() && m.loading && m.error.is_none() {
                let skel_rows = crate::skeleton::fill_rows(
                    (self.size.height - 160.).max(440.),
                    220.,
                    3,
                    10,
                );
                return page.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .child(crate::skeleton::card_grid(
                            "market-skel",
                            p,
                            columns as usize,
                            (columns as usize) * skel_rows,
                            204.,
                        )),
                );
            }
            if !m.has_cached_data()
                && let Some(raw) = &m.error
            {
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
                        s.packs.market.invalidate_view();
                        cx.notify();
                    }),
                ))
                .into_any_element()
            } else if !query.trim().is_empty() {
                let trimmed = query.trim();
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
                        s.packs.market.invalidate_view();
                        cx.notify();
                    }),
                ))
                .into_any_element()
            } else if m.tab == 3 {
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
                ))
                .into_any_element()
            } else if m.tab == 2 {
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
                        s.packs.market.invalidate_view();
                        cx.notify();
                    }),
                ))
                .into_any_element()
            } else {
                self.empty_state(
                    "market-catalog-empty",
                    EmptySize::Page,
                    EmptyKind::FirstUse,
                    self.t("emptyStates.firstUse.marketplaceCatalogTitle"),
                )
                .description(self.t("emptyStates.firstUse.marketplaceCatalogDesc"))
                .icon("sparkles")
                .into_any_element()
            }
        } else {
            let elapsed = m.loaded_at.elapsed().as_secs_f32() * 1000.;
            let cols = columns as usize;
            let row_count = m.view.len().div_ceil(cols);
            uniform_list(
                "market-list",
                row_count,
                cx.processor(move |s, range: std::ops::Range<usize>, w, cx| {
                    let p = s.p;
                    let items = &s.packs.market.view;
                    range
                        .map(|row_idx| {
                            let start = row_idx * cols;
                            let end = (start + cols).min(items.len());
                            div()
                                .grid()
                                .grid_cols(columns)
                                .w_full()
                                .gap(dp(16.))
                                .pb(dp(16.))
                                .children((start..end).map(|idx| {
                                    let item = &items[idx];
                                    let id = item.id.clone();
                                    let installed = s.styles.iter().any(|st| {
                                        st.id == item.id
                                            || st.origin_pack_id.as_deref()
                                                == Some(item.id.as_str())
                                    });
                                    let review_badge = (s.packs.market.tab == 3)
                                        .then(|| s.packs.market.mine.get(&item.id))
                                        .flatten()
                                        .map(|state| {
                                            let key = match state.as_str() {
                                                "approved" | "published" => {
                                                    "desktop.reviewApproved"
                                                }
                                                "rejected" => "desktop.reviewRejected",
                                                _ => "desktop.reviewPending",
                                            };
                                            (state.as_str(), s.t(key))
                                        });
                                    let top = col()
                                        .w_full()
                                        .min_w_0()
                                        .gap(dp(8.))
                                        .overflow_hidden()
                                        .child(
                                            row()
                                                .w_full()
                                                .gap(dp(6.))
                                                .min_w_0()
                                                .child(
                                                    p.truncated(
                                                        item.name.clone(),
                                                        16.,
                                                        FontWeight::SEMIBOLD,
                                                        p.ink,
                                                    )
                                                    .flex_1(),
                                                )
                                                .when_some(review_badge, |r, (raw, text)| {
                                                    let badge = p.badge(text).flex_shrink_0();
                                                    r.child(match raw {
                                                        "approved" | "published" => badge
                                                            .bg(p.green.opacity(0.14))
                                                            .text_color(p.green),
                                                        "rejected" => badge
                                                            .bg(p.red.opacity(0.14))
                                                            .text_color(p.red),
                                                        _ => badge.bg(p.subtle).text_color(p.blue),
                                                    })
                                                })
                                                .when(installed && s.packs.market.tab != 3, |r| {
                                                    r.child(
                                                        p.badge(s.t("desktop.installedBadge"))
                                                            .bg(p.subtle)
                                                            .text_color(p.blue)
                                                            .flex_shrink_0(),
                                                    )
                                                }),
                                        )
                                        .child(
                                            row()
                                                .gap(dp(6.))
                                                .min_w_0()
                                                .child(s.github_avatar(&item.author_login, 20.))
                                                .child({
                                                    let meta: SharedString = format!(
                                                        "@{} · v{}",
                                                        item.author_login, item.version
                                                    )
                                                    .into();
                                                    p.numeric(meta.clone(), 12., p.muted)
                                                        .min_w_0()
                                                        .truncate()
                                                        .hover_if_truncated(
                                                            p,
                                                            12.,
                                                            FontWeight::NORMAL,
                                                            meta,
                                                        )
                                                }),
                                        )
                                        .child(
                                            col()
                                                .w_full()
                                                .min_w_0()
                                                .h(dp(60.))
                                                .overflow_hidden()
                                                .child(
                                                    paragraph(
                                                        item.description.clone(),
                                                        13.,
                                                        p.text,
                                                    )
                                                    .line_height(dp(20.))
                                                    .line_clamp(3)
                                                    .text_ellipsis()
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
                                        .hover(move |d| d.bg(p.surface))
                                        .child(top)
                                        .child(
                                            row()
                                                .flex_shrink_0()
                                                .gap(dp(6.))
                                                .justify_between()
                                                .child(
                                                    p.numeric(
                                                        format!("↓ {}", item.download_count),
                                                        12.,
                                                        p.muted,
                                                    )
                                                    .min_w(dp(34.))
                                                    .flex_shrink_0(),
                                                )
                                                .child(s.item_actions("card", item, cx)),
                                        )
                                        .on_press(s.click(cx, move |s, _, cx| {
                                            s.marketplace_detail(&id, cx)
                                        }));
                                    crate::motion::stagger(idx, elapsed, w, card)
                                }))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .with_item_height(dp(220.).to_pixels(w.rem_size()))
            .flex_1()
            .min_h_0()
            .w_full()
            .into_any_element()
        };
        page.child(
            col()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(crate::motion::Disclosure {
                    id: "market-refresh-error-slot".into(),
                    body: refresh_error,
                })
                .child(content),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{HashSet, Item, Market, MarketplaceDetail, build_market_view};

    fn pack(id: &str, name: &str, published_at: &str, likes: i64) -> Item {
        Item {
            id: id.into(),
            slug: id.into(),
            name: name.into(),
            description: format!("Desc for {name}"),
            author_login: "alice".into(),
            version: "1.0.0".into(),
            base_mode: "light".into(),
            tags: vec!["writing".into()],
            like_count: likes,
            download_count: 10,
            published_at: published_at.into(),
            updated_at: published_at.into(),
            origin_pack_id: None,
            origin_author_login: None,
        }
    }

    #[test]
    fn marketplace_tabs_derive_locally_without_refetching() {
        let items = vec![
            pack("a", "Popular Pack", "2026-01-01T00:00:00Z", 50),
            pack("b", "Newest Pack", "2026-03-01T00:00:00Z", 10),
            pack("c", "Mid Pack", "2026-02-01T00:00:00Z", 30),
        ];
        let my_packs = vec![pack("mine-1", "My Draft", "2026-04-01T00:00:00Z", 1)];
        let mut liked = HashSet::new();
        liked.insert("c".to_string());
        liked.insert("mine-1".to_string());

        // Popular keeps server order
        let pop = build_market_view(0, true, &items, &my_packs, &liked, "");
        assert_eq!(pop.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), vec!["a", "b", "c"]);

        // Newest sorts descending by published_at
        let newest = build_market_view(1, true, &items, &my_packs, &liked, "");
        assert_eq!(newest.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), vec!["b", "c", "a"]);

        // Liked filters locally across catalog + my_packs
        let favs = build_market_view(2, true, &items, &my_packs, &liked, "");
        assert_eq!(favs.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), vec!["c", "mine-1"]);
        assert!(build_market_view(2, false, &items, &my_packs, &liked, "").is_empty());

        // My published uses prefetched my_packs locally
        let own = build_market_view(3, true, &items, &my_packs, &liked, "");
        assert_eq!(own.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), vec!["mine-1"]);

        // Local search filters any tab immediately
        let searched = build_market_view(1, true, &items, &my_packs, &liked, "mid");
        assert_eq!(searched.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), vec!["c"]);
    }

    #[test]
    fn marketplace_detail_expands_optimistically_then_uses_cache() {
        let mut market = Market {
            items: vec![pack("p1", "智能分项作业", "2026-03-01T00:00:00Z", 12)],
            ..Default::default()
        };
        market.sync_view("");

        // First open: immediately populates preview summary from list and marks detail_loading
        let author = market.open_detail_optimistic("p1");
        assert_eq!(author.as_deref(), Some("alice"));
        assert!(market.detail_loading);
        assert!(market.detail_error.is_none());
        let detail = market.detail.as_ref().expect("preview opens immediately");
        assert_eq!(detail.summary.name, "智能分项作业");
        assert!(detail.prompt.is_empty());

        // After detail arrives, populate cache and close
        let full = MarketplaceDetail {
            summary: pack("p1", "智能分项作业", "2026-03-01T00:00:00Z", 15),
            prompt: "Loaded full prompt".into(),
            state: "published".into(),
        };
        market.detail_cache.insert("p1".into(), full);
        let req_before = market.detail_request;
        market.close_detail();
        assert!(market.detail.is_none());
        assert!(!market.detail_loading);
        assert_eq!(market.detail_request, req_before + 1);

        // Second open: reuses cached prompt immediately with detail_loading = false
        let author2 = market.open_detail_optimistic("p1");
        assert_eq!(author2.as_deref(), Some("alice"));
        assert!(!market.detail_loading);
        let cached = market.detail.as_ref().expect("cached preview opens immediately");
        assert_eq!(cached.prompt, "Loaded full prompt");
    }
}
