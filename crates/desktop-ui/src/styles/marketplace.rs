use super::*;
use crate::shell::Page;
use openless_core::{
    MarketplaceDetail, MarketplaceListItem as Item,
    github_identity::login::{
        CountdownTick, LoginUpdate, OAuthErrorKind, OAuthPhase, OAuthState, PollStep,
    },
    marketplace_catalog::{MarketTab, MarketplaceCatalog, PublishPlan, Review},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

fn format_countdown(secs: u64) -> String {
    if secs >= 3600 {
        let hours = secs / 3600;
        let mins = (secs % 3600) / 60;
        let rem = secs % 60;
        format!("{hours}:{mins:02}:{rem:02}")
    } else {
        let mins = secs / 60;
        let rem = secs % 60;
        format!("{mins:02}:{rem:02}")
    }
}

fn oauth_error_text(
    lang: crate::locale::Language,
    kind: OAuthErrorKind,
    raw: &str,
) -> SharedString {
    match kind {
        OAuthErrorKind::Expired => lang.t("desktop.oauthExpired"),
        OAuthErrorKind::Denied => lang.t("marketplace.oauth.denied"),
        OAuthErrorKind::Cancelled => lang.t("marketplace.oauth.cancelled"),
        OAuthErrorKind::Other => raw.to_owned().into(),
    }
}

const CARD_GAP: f32 = 16.;
const CARD_HEIGHT: f32 = 204.;
const ROW_STRIDE: f32 = CARD_HEIGHT + CARD_GAP;

#[derive(Clone, Copy)]
struct CardGrid {
    columns: usize,
    gap: Pixels,
    card: Size<Pixels>,
}

impl CardGrid {
    fn new(columns: usize, width: Pixels, rem: Pixels) -> Self {
        let gap = dp(CARD_GAP).to_pixels(rem);
        let card = size(
            (width + gap) / columns as f32 - gap,
            dp(CARD_HEIGHT).to_pixels(rem),
        );
        Self { columns, gap, card }
    }

    fn slot(self, index: usize) -> Point<Pixels> {
        point(
            (self.card.width + self.gap) * (index % self.columns) as f32,
            (self.card.height + self.gap) * (index / self.columns) as f32,
        )
    }
}

struct Reorder {
    travel: Pixels,
    visible_before: Vec<usize>,
    origins: HashMap<String, Point<Pixels>>,
    started: Instant,
    duration_ms: f32,
}

impl Reorder {
    fn begin(
        items: &[Item],
        grid: CardGrid,
        scroll: Point<Pixels>,
        height: Pixels,
        previous: Option<&Self>,
        now: Instant,
    ) -> Self {
        let pitch = grid.card.height + grid.gap;
        // Keep partial rows intact as the last outgoing row meets the first incoming one.
        let travel = pitch * (f32::from(height) / f32::from(pitch)).ceil();
        let origins = items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                let slot = grid.slot(index);
                let offset = previous
                    .map_or_else(Point::default, |motion| motion.offset(&item.id, slot, now));
                let position = slot + offset + scroll;
                (position.y < height && position.y + grid.card.height > px(0.))
                    .then(|| (item.id.clone(), position))
            })
            .collect();
        let cfg = crate::motion::config();
        Self {
            origins,
            visible_before: Vec::new(),
            travel,
            started: now,
            duration_ms: cfg.scale_ms(cfg.list_duration_ms),
        }
    }

    fn index_visible(&mut self, items: &[Item]) {
        self.visible_before = items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| self.origins.contains_key(&item.id).then_some(i))
            .collect();
    }

    fn remaining(&self, now: Instant) -> f32 {
        let t = now.duration_since(self.started).as_secs_f32() * 1000. / self.duration_ms;
        if t >= 1. {
            0.
        } else {
            1. - crate::motion::EASE_OUT_STRONG.at(t)
        }
    }

    fn offset(&self, id: &str, target: Point<Pixels>, now: Instant) -> Point<Pixels> {
        let remaining = self.remaining(now);
        match self.origins.get(id) {
            Some(from) if target.y >= self.travel => {
                *from - target - point(px(0.), self.travel * (1. - remaining))
            }
            Some(from) => (*from - target) * remaining,
            None => point(px(0.), self.travel * remaining),
        }
    }
}

pub struct Market {
    reorder: Option<Reorder>,
    tab: MarketTab,
    scroll: UniformListScrollHandle,
    withdrawing: Option<String>,
    withdrawn: Option<String>,
    request: u64,
    detail_request: u64,
    loading: bool,
    loaded: bool,
    error: Option<SharedString>,
    pub(crate) catalog: MarketplaceCatalog,
    view_key: Option<(MarketTab, String)>,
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
    oauth: OAuthState,
    poll_task: Option<Task<()>>,
    countdown_task: Option<Task<()>>,
    upload: Option<String>,
}

impl Default for Market {
    fn default() -> Self {
        Self {
            tab: MarketTab::Popular,
            reorder: None,
            scroll: UniformListScrollHandle::default(),
            withdrawing: None,
            withdrawn: None,
            request: 0,
            detail_request: 0,
            loading: false,
            loaded: false,
            error: None,
            catalog: MarketplaceCatalog::default(),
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
            oauth: OAuthState::default(),
            poll_task: None,
            countdown_task: None,
            upload: None,
        }
    }
}

impl Market {
    fn grid(&self, columns: usize, rem: Pixels) -> CardGrid {
        let width = self.scroll.0.borrow().base_handle.bounds().size.width;
        CardGrid::new(columns, width, rem)
    }

    fn switch_tab(&mut self, next: MarketTab, columns: usize, rem: Pixels) {
        let now = Instant::now();
        use MarketTab::{Newest, Popular};
        self.reorder = if matches!((self.tab, next), (Popular, Newest) | (Newest, Popular))
            && !crate::capsule::reduced_motion()
        {
            let scroll = self.scroll.0.borrow();
            Some(Reorder::begin(
                &self.view,
                self.grid(columns, rem),
                scroll.base_handle.offset(),
                scroll.base_handle.bounds().size.height,
                self.reorder.as_ref(),
                now,
            ))
        } else {
            None
        };
        self.tab = next;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.view_key = None;
    }

    fn invalidate_view(&mut self) {
        self.reorder = None;
        self.view_key = None;
    }

    fn sync_view(&mut self, query: &str) {
        let trimmed = query.trim();
        if self
            .view_key
            .as_ref()
            .is_none_or(|(tab, q)| self.tab != *tab || q != trimmed)
        {
            self.view = self.catalog.query(self.tab, trimmed);
            if let Some(motion) = self.reorder.as_mut() {
                motion.index_visible(&self.view);
            }
            self.view_key = Some((self.tab, trimmed.to_owned()));
        }
    }

    fn has_cached_data(&self) -> bool {
        self.loaded || self.catalog.summaries().next().is_some()
    }

    fn needs_load(&self, login: &str) -> bool {
        !self.loading
            && ((!self.loaded && self.error.is_none())
                || (!self.oauth.is_active()
                    && self.last_login.as_deref().is_some_and(|old| old != login)))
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
            .chain(self.catalog.summaries())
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
            let state = self.catalog.state(id).unwrap_or_default().to_owned();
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
        self.packs
            .market
            .scroll
            .scroll_to_item(0, ScrollStrategy::Top);
        self.packs.market.invalidate_view();
        if !self.packs.market.has_cached_data() && !self.packs.market.loading {
            self.market_load(cx);
            return;
        }
        cx.notify();
    }
    pub(crate) fn market_on_focus(&mut self, cx: &mut Context<Self>) {
        let m = &self.packs.market;
        if m.loading || m.oauth.is_active() {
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
        let core = self.desktop.core.clone();
        cx.notify();
        self.work(
            cx,
            async move { Ok(core.marketplace_catalog().await?) },
            move |s, result, cx| {
                let m = &mut s.packs.market;
                if m.request != seq {
                    return;
                }
                let was_loaded = m.has_cached_data();
                m.loading = false;
                match result {
                    Ok(update) => {
                        m.catalog.apply(update);
                        let authors: Vec<String> = m
                            .catalog
                            .summaries()
                            .map(|item| item.author_login.clone())
                            .collect();
                        let signed_in = m.catalog.signed_in;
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
                            s.toast_status(
                                s.lang.fmt("marketplace.errors.detail", &[("err", raw)]),
                                ToastTone::Error,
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
            .catalog
            .summaries()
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
                let background = s.page != Page::Marketplace;
                let notice = match result {
                    Ok(pack) => {
                        let pack_id = pack.id;
                        let message = s.lang.fmt("marketplace.installed", &[("name", pack.name)]);
                        s.reload(cx);
                        crate::ui::CompletionNotice::done(message, "").action(
                            s.t("desktop.useNow"),
                            std::rc::Rc::new(move |s, _, cx| {
                                s.activate_style(pack_id.clone(), cx);
                            }),
                        )
                    }
                    Err(error) => {
                        let message = s
                            .lang
                            .fmt("marketplace.errors.install", &[("err", error.to_string())]);
                        crate::ui::CompletionNotice::failed(s.t("marketplace.installBtn"), message)
                            .action(
                                s.t("emptyStates.tryAgain"),
                                std::rc::Rc::new(move |s, _, cx| {
                                    s.install(retry_id.clone(), cx);
                                }),
                            )
                    }
                };
                s.finish_progress_toast(progress_id, notice.background(background), cx);
            },
        );
    }
    fn download(&self, id: String, cx: &mut Context<Self>) {
        let core = self.desktop.core.clone();
        let runtime = tokio::runtime::Handle::current();
        self.export_file(
            openless_core::style_packs::editing::archive_name(&id),
            None,
            cx,
            move |path| {
                runtime.block_on(core.download_marketplace_archive(id, path))?;
                Ok(())
            },
        );
    }
    fn like(&mut self, id: String, w: &mut Window, cx: &mut Context<Self>) {
        if !self.packs.market.catalog.signed_in {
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
                        m.catalog.apply_like(&target, &value);
                        if let Some(detail) = m.detail.as_mut().filter(|p| p.summary.id == target) {
                            detail.summary.like_count = value.like_count;
                        }
                        if let Some(cached) = m.detail_cache.get_mut(&target) {
                            cached.summary.like_count = value.like_count;
                        }
                        m.invalidate_view();
                    }
                    Err(err) => s.toast_status(
                        s.lang
                            .fmt("marketplace.errors.like", &[("err", err.to_string())]),
                        ToastTone::Error,
                        cx,
                    ),
                }
            },
        );
    }

    fn cancel_oauth_request(core: Arc<openless_core::OpenLessBackend>, id: Option<String>) {
        if let Some(id) = id {
            tokio::spawn(async move {
                let _ = core.github_cancel_device_flow(Some(id)).await;
            });
        }
    }

    fn cancel_oauth_sign_in(&mut self, epoch: u64, serial: u64, cx: &mut Context<Self>) {
        if self.modal_id() != serial {
            return;
        }
        let market = &mut self.packs.market;
        let id = market.oauth.cancel(epoch);
        market.poll_task = None;
        market.countdown_task = None;
        Self::cancel_oauth_request(self.desktop.core.clone(), id);
        if self.ui.dialog_visible() {
            self.confirmed(cx);
        } else {
            cx.notify();
        }
    }

    fn oauth_error(&mut self, cancel: Option<String>, cx: &mut Context<Self>) {
        Self::cancel_oauth_request(self.desktop.core.clone(), cancel);
        self.sync_close_guard(cx);
        cx.notify();
    }

    fn spawn_oauth_tasks(
        &mut self,
        epoch: u64,
        serial: u64,
        for_sync: bool,
        cx: &mut Context<Self>,
    ) {
        let OAuthPhase::Waiting { expires_at, .. } = self.packs.market.oauth.phase() else {
            return;
        };
        let expires_at = *expires_at;
        let service = self.desktop.core.clone();
        let countdown_task = cx.spawn(async move |view, cx| {
            loop {
                let rem = expires_at.saturating_duration_since(Instant::now());
                let sub_sec = rem.as_millis() % 1000;
                let step_ms = if sub_sec == 0 { 1000 } else { sub_sec };
                let sleep = Duration::from_millis(step_ms as u64).min(rem);
                if !sleep.is_zero() {
                    Timer::after(sleep).await;
                }
                let outcome = view.update(cx, |s, cx| {
                    if s.modal_id() != serial || !s.ui.dialog_visible() {
                        let id = s.packs.market.oauth.cancel(epoch);
                        Self::cancel_oauth_request(s.desktop.core.clone(), id);
                        return false;
                    }
                    match s.packs.market.oauth.tick_countdown(epoch, Instant::now()) {
                        CountdownTick::Ignore => false,
                        CountdownTick::Unchanged => true,
                        CountdownTick::Updated(_) => {
                            cx.notify();
                            true
                        }
                        CountdownTick::Expired { cancel } => {
                            s.oauth_error(cancel, cx);
                            false
                        }
                    }
                });
                if !matches!(outcome, Ok(true)) {
                    break;
                }
            }
        });
        let poll_task = cx.spawn(async move |view, cx| {
            loop {
                let Ok(Some(sleep)) = view.read_with(cx, |s, _| {
                    s.packs.market.oauth.next_poll(epoch, Instant::now())
                }) else {
                    break;
                };
                if !sleep.is_zero() {
                    Timer::after(sleep).await;
                }
                let Ok(Some(flow_id)) = view.update(cx, |s, cx| {
                    if s.modal_id() != serial || !s.ui.dialog_visible() {
                        Self::cancel_oauth_request(
                            service.clone(),
                            s.packs.market.oauth.cancel(epoch),
                        );
                        return None;
                    }
                    match s.packs.market.oauth.begin_poll(epoch, Instant::now()) {
                        PollStep::Request(id) => Some(id),
                        PollStep::Expired { cancel } => {
                            s.oauth_error(cancel, cx);
                            None
                        }
                        PollStep::Ignore => None,
                    }
                }) else {
                    break;
                };
                let poll_service = service.clone();
                let id = flow_id.clone();
                let Ok(result) =
                    tokio::spawn(async move { poll_service.github_poll_device_flow(id).await })
                        .await
                else {
                    break;
                };
                let keep_polling = view.update(cx, |s, cx| {
                    if s.modal_id() != serial || !s.ui.dialog_visible() {
                        let id = s.packs.market.oauth.cancel_after_poll(epoch, result);
                        Self::cancel_oauth_request(service.clone(), id);
                        return false;
                    }
                    match s
                        .packs
                        .market
                        .oauth
                        .finish_poll(epoch, &flow_id, result, Instant::now())
                    {
                        LoginUpdate::Ignore => false,
                        LoginUpdate::Waiting => true,
                        LoginUpdate::Ended { cancel } => {
                            s.packs.market.countdown_task = None;
                            s.oauth_error(cancel, cx);
                            false
                        }
                        LoginUpdate::Authorized(login) => {
                            s.packs.market.countdown_task = None;
                            s.confirmed(cx);
                            s.prefetch_avatar(&login, None, cx);
                            s.refresh_preferences();
                            s.packs.market.catalog.signed_in = true;
                            if for_sync {
                                s.configure_official(cx);
                            } else {
                                s.refresh_cloud(cx);
                            }
                            s.toast_status(
                                s.lang
                                    .fmt("marketplace.oauth.successAs", &[("login", login)]),
                                ToastTone::Done,
                                cx,
                            );
                            if s.page == Page::Marketplace {
                                s.market_load(cx);
                            }
                            false
                        }
                    }
                });
                if !matches!(keep_polling, Ok(true)) {
                    break;
                }
            }
        });
        self.packs.market.countdown_task = Some(countdown_task);
        self.packs.market.poll_task = Some(poll_task);
    }

    pub fn sign_in(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.begin_sign_in(w, cx, false);
    }

    pub(crate) fn sign_in_for_sync(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.begin_sign_in(w, cx, true);
    }

    fn begin_sign_in(&mut self, w: &mut Window, cx: &mut Context<Self>, for_sync: bool) {
        if self.ui.dialog_visible() {
            return;
        }
        let Some((epoch, attempt)) = self.packs.market.oauth.begin() else {
            return;
        };
        self.packs.market.countdown_task = None;
        self.packs.market.poll_task = None;
        let service = self.desktop.core.clone();
        let spec = crate::ui::DialogSpec::new(
            self.t("marketplace.oauth.title"),
            "",
            self.t("marketplace.oauth.openBrowserBtn"),
        )
        .submit_when(|s, _| {
            matches!(
                s.packs.market.oauth.phase(),
                OAuthPhase::Waiting { .. } | OAuthPhase::Error { .. }
            )
        })
        .content(move |s, cx| {
            let p = s.p;
            let inner = match s.packs.market.oauth.phase() {
                OAuthPhase::Error { kind, message } => col()
                    .gap(dp(12.))
                    .child(paragraph(
                        oauth_error_text(s.lang, *kind, message),
                        13.,
                        p.red,
                    ))
                    .child(
                        row().child(
                            p.button("oauth-regenerate", s.t("desktop.regenerateCode"))
                                .on_press(s.click(cx, move |s, w, cx| {
                                    s.confirmed(cx);
                                    s.begin_sign_in(w, cx, for_sync);
                                })),
                        ),
                    ),
                OAuthPhase::Waiting {
                    flow,
                    remaining_secs,
                    ..
                } => {
                    let code = flow.user_code.clone();
                    let rem = *remaining_secs;
                    let countdown_color = if rem <= 60 {
                        Hsla::from(rgb(if p.dark { 0xfbbf24 } else { 0xd97706 }))
                    } else {
                        p.muted
                    };
                    let countdown = s.lang.fmt(
                        "marketplace.oauth.expiresIn",
                        &[("time", format_countdown(rem))],
                    );
                    let widest_countdown = s
                        .lang
                        .fmt("marketplace.oauth.expiresIn", &[("time", "8:88:88".into())]);
                    let copy_key = format!("oauth-code:{}", s.modal_id());
                    let code_copied = s.is_copied(&copy_key);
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
                                .flex_wrap()
                                .gap(dp(8.))
                                .p(dp(16.))
                                .rounded(radius::inner(radius::DIALOG, 20.))
                                .bg(p.surface)
                                .justify_between()
                                .child(
                                    SemanticText::key(code.clone())
                                        .label(p, 22., FontWeight::MEDIUM, p.ink)
                                        .flex_1(),
                                )
                                .child(
                                    p.copy_icon(
                                        "copy-code",
                                        "copy",
                                        code_copied,
                                        s.t(if code_copied {
                                            "common.copied"
                                        } else {
                                            "common.copy"
                                        }),
                                    )
                                    .flex_shrink_0()
                                    .on_press(s.click(
                                        cx,
                                        move |s, _, cx| {
                                            s.copy_for_key(copy_key.clone(), code.clone(), cx)
                                        },
                                    )),
                                ),
                        )
                        .child(
                            row()
                                .w_full()
                                .flex_wrap()
                                .justify_between()
                                .items_center()
                                .gap(dp(8.))
                                .child(
                                    paragraph(s.t("marketplace.oauth.waiting"), 12., p.muted)
                                        .flex_1()
                                        .min_w(dp(120.)),
                                )
                                .child(
                                    row()
                                        .gap(dp(4.))
                                        .flex_shrink_0()
                                        .justify_end()
                                        .child(icon("clock", 12., countdown_color))
                                        .child(p.locked_numeric(
                                            countdown,
                                            widest_countdown,
                                            12.,
                                            countdown_color,
                                        )),
                                ),
                        )
                }
                OAuthPhase::Idle | OAuthPhase::Starting | OAuthPhase::Authorized { .. } => col()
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
                    .child(crate::skeleton::document_lines("oauth-wait-skel", p, 1)),
            };
            col()
                .w_full()
                .min_h(dp(196.))
                .justify_between()
                .child(inner)
        });
        self.dialog(spec, w, cx, move |s, _, w, cx| {
            match s.packs.market.oauth.phase() {
                OAuthPhase::Waiting { flow, .. } => {
                    cx.open_url(&flow.verification_uri);
                }
                OAuthPhase::Error { .. } => {
                    s.confirmed(cx);
                    s.begin_sign_in(w, cx, for_sync);
                }
                _ => {}
            }
        });
        let serial = self.modal_id();
        self.dialog_close_guard(crate::actions::CloseGuardSpec {
            title: self.t("marketplace.oauth.cancelConfirmTitle"),
            message: self.t("marketplace.oauth.cancelConfirmBody"),
            keep_label: self.t("marketplace.oauth.cancelConfirmKeep"),
            stop_label: self.t("marketplace.oauth.cancelConfirmStop"),
            active: std::rc::Rc::new(|s| s.packs.market.oauth.is_active()),
            on_stop: std::rc::Rc::new(move |s, _, cx| s.cancel_oauth_sign_in(epoch, serial, cx)),
        });
        let stop = service.clone();
        let attempt_for_drop = attempt.clone();
        self.on_cancel(move || {
            Self::cancel_oauth_request(stop.clone(), attempt_for_drop.cancel());
        });
        cx.spawn(async move |view, cx| {
            let service_for_start = service.clone();
            let attempt_for_start = attempt.clone();
            let operation =
                tokio::spawn(async move { attempt_for_start.start(&service_for_start).await });
            let result = operation
                .await
                .map_err(anyhow::Error::from)
                .and_then(|r| r.map_err(Into::into));
            let flow = match result {
                Ok(flow) => flow,
                Err(err) => {
                    if attempt.is_cancelled() {
                        return;
                    }
                    let _ = view.update(cx, |s, cx| {
                        if !s.packs.market.oauth.on_start_failed(epoch, err.to_string()) {
                            return;
                        }
                        if serial == s.modal_id() && s.ui.dialog_visible() {
                            s.sync_close_guard(cx);
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            let active = view.update(cx, |s, cx| {
                if !s.packs.market.oauth.is_current(epoch) {
                    return false;
                }
                if s.modal_id() != serial || !s.ui.dialog_visible() {
                    let id = s.packs.market.oauth.cancel(epoch);
                    Self::cancel_oauth_request(s.desktop.core.clone(), id);
                    return false;
                }
                if !s
                    .packs
                    .market
                    .oauth
                    .on_flow_started(epoch, flow, Instant::now())
                {
                    s.oauth_error(None, cx);
                    return false;
                }
                if for_sync && let OAuthPhase::Waiting { flow, .. } = s.packs.market.oauth.phase() {
                    cx.open_url(&flow.verification_uri);
                }
                s.spawn_oauth_tasks(epoch, serial, for_sync, cx);
                cx.notify();
                true
            });
            if !matches!(active, Ok(true)) {
                Self::cancel_oauth_request(service, attempt.cancel());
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
        let (selected, candidates) = match PublishPlan::prepare(&self.prefs, &self.styles, key) {
            PublishPlan::SignIn => return self.sign_in(w, cx),
            PublishPlan::CreatePack => {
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
            PublishPlan::Choose {
                selected,
                candidates,
            } => (selected, candidates),
        };
        self.packs.market.upload = Some(selected.to_owned());
        let login = self.prefs.marketplace_dev_login.clone();
        let choices = candidates
            .into_iter()
            .map(|p| (p.id.clone(), format!("{} · {}", p.name, p.version)))
            .collect::<Vec<_>>();
        let spec = crate::ui::DialogSpec::new(
            self.t("marketplace.uploadTitle"),
            self.lang.fmt("marketplace.uploadHint", &[("login", login)]),
            self.t("marketplace.upload.confirmBtn"),
        )
        .content(move |s, cx| {
            let p = s.p;
            col().child(
                OverlayScroll::new(
                    "upload-packs",
                    p,
                    col().children(choices.iter().enumerate().map(|(index, (id, label_text))| {
                        let id = id.clone();
                        row()
                            .id(("upload", index))
                            .checkbox(
                                label_text.clone(),
                                s.packs.market.upload.as_ref() == Some(&id),
                            )
                            .flex_shrink_0()
                            .px(dp(12.))
                            .h(dp(38.))
                            .gap(dp(8.))
                            .rounded(radius::inner(radius::DIALOG, 20.))
                            .cursor_pointer()
                            .hover(move |d| d.bg(p.surface))
                            .active(move |d| d.bg(p.pressed_bg()))
                            .child(p.check(s.packs.market.upload.as_ref() == Some(&id)))
                            .child(
                                p.truncated(label_text.clone(), 13., FontWeight::NORMAL, p.text)
                                    .flex_1(),
                            )
                            .on_press(s.click(cx, move |s, _, cx| {
                                s.packs.market.upload = Some(id.clone());
                                cx.notify();
                            }))
                    })),
                )
                .fit_content()
                .surface(p.card)
                .max_h(dp(285.)),
            )
        });
        self.dialog(spec, w, cx, move |s, _, _, cx| {
            let Some(key) = s.packs.market.upload.clone() else {
                return;
            };
            let service = s.desktop.core.services().marketplace.clone();
            let origin = origin.clone();
            s.save_dialog(
                cx,
                async move { Ok(service.upload(key, origin).await?) },
                |s, _, cx| {
                    s.toast_status(s.t("marketplace.uploaded"), ToastTone::Done, cx);
                    if s.page == Page::Marketplace {
                        s.market_load(cx);
                    }
                },
            );
        });
    }
    fn finish_withdrawal(&mut self, id: &str, cx: &mut Context<Self>) {
        let market = &mut self.packs.market;
        if market.withdrawn.as_deref() != Some(id) {
            return;
        }
        market.withdrawn = None;
        market.catalog.remove_withdrawn(id);
        market.invalidate_view();
        if self.page == Page::Marketplace {
            self.market_load(cx);
        }
        cx.notify();
    }

    fn withdraw(&mut self, id: String, cx: &mut Context<Self>) {
        let market = &mut self.packs.market;
        if market.withdrawing.is_some()
            || market.withdrawn.is_some()
            || market.tab != MarketTab::Mine
            || !market.catalog.can_withdraw(&id)
        {
            return;
        }
        market.withdrawing = Some(id.clone());
        let service = self.desktop.core.services().marketplace.clone();
        let key = id.clone();
        self.work(
            cx,
            async move { Ok(service.delete(key).await?) },
            move |s, result, cx| {
                let market = &mut s.packs.market;
                market.withdrawing = None;
                if let Err(error) = result {
                    s.toast_status(error.to_string(), ToastTone::Error, cx);
                    return;
                }
                market.detail_cache.remove(&id);
                if market
                    .detail
                    .as_ref()
                    .is_some_and(|item| item.summary.id == id)
                {
                    market.close_detail();
                }
                market.withdrawn = Some(id.clone());
                s.toast_status(
                    s.t("marketplace.detail.withdrawSuccess"),
                    ToastTone::Done,
                    cx,
                );
                // A filtered or scrolled-out card can disappear before its last frame.
                let duration = crate::motion::config().scale_ms(crate::motion::DURATION_MD_EXIT_MS);
                cx.spawn(async move |view, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(duration as u64 + 80))
                        .await;
                    let _ = view.update(cx, |s, cx| s.finish_withdrawal(&id, cx));
                })
                .detach();
            },
        );
        cx.notify();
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
            market.tab == MarketTab::Mine,
            |d| {
                let compact = scope == "card";
                let title = self.t("marketplace.detail.withdrawBtn");
                let trigger = if compact {
                    p.tool(scoped("withdraw"), "trash", title.clone())
                } else {
                    p.button(scoped("withdraw"), title.clone())
                        .text_color(p.red)
                };
                let button = if market.withdrawing.is_some() || market.withdrawn.is_some() {
                    trigger.opacity(0.45).cursor_default().into_any_element()
                } else {
                    Popconfirm::new(
                        scoped("confirm-withdraw"),
                        p,
                        trigger,
                        self.lang
                            .fmt("marketplace.detail.withdrawScope", &[("name", name)]),
                        title,
                        self.t("common.cancel"),
                        self.click(cx, move |s, _, cx| s.withdraw(withdraw.clone(), cx)),
                    )
                    .into_any_element()
                };
                d.child(button).child(
                    p.primary(
                        scoped("update"),
                        self.t("marketplace.myPacks.actions.update"),
                    )
                    .when(compact, |d| d.px(dp(10.)))
                    .on_press(self.click(cx, move |s, w, cx| {
                        s.publish("", Some(update.clone()), w, cx)
                    })),
                )
            },
            |d| {
                let liked = market.catalog.is_liked(&item.id);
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
                                .min_w(dp(38.))
                                .justify_end()
                                .flex_shrink_0(),
                        )
                        .on_press(self.click(cx, move |s, w, cx| s.like(like.clone(), w, cx))),
                )
                .child(
                    p.tool(
                        download_id,
                        "download",
                        self.t("marketplace.downloadZipBtn"),
                    )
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
                                    d.on_press(
                                        self.click(cx, move |s, _, cx| {
                                            s.install(install.clone(), cx)
                                        }),
                                    )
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
    pub(crate) fn market_preview_layer(
        &self,
        w: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let detail = self.packs.market.detail.as_ref()?;
        let p = self.p;
        let item = &detail.summary;
        let narrow = narrow_detail(self.size.width);
        let layer = &self.motion.preview;
        let origin = self.packs.market.detail_origin.unwrap_or_else(|| {
            let vp = w.viewport_size();
            point(vp.width * 0.5, vp.height * 0.5)
        });
        let close_btn = self.motion.preview_close.show(
            ("market-close", &item.id),
            crate::motion::Effect::PreviewButtons,
            p.control("back-market")
                .named(self.t("modal.back"))
                .px(dp(8.))
                .h(dp(32.))
                .gap(dp(4.))
                .child(icon("chevLeft", 14., p.text))
                .child(self.t("modal.back"))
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
            .when_else(
                narrow,
                |d| d.size_full(),
                |d| {
                    d.w(dp(780.))
                        .max_w(relative(0.92))
                        .h(relative(0.84))
                        .max_h(dp(720.))
                        .rounded(radius::dialog())
                        .shadow_xl()
                },
            )
            .p(dp(20.))
            .gap(dp(16.))
            .bg(p.bg)
            .child(
                row()
                    .flex_shrink_0()
                    .gap(dp(10.))
                    .when(narrow, |d| d.flex_wrap())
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
                                        p.tabular(p.truncated(
                                            format!("@{} · v{}", item.author_login, item.version),
                                            12.,
                                            FontWeight::MEDIUM,
                                            p.muted,
                                        ))
                                        .flex_1(),
                                    ),
                            )
                            .child(p.truncated(item.name.clone(), 20., FontWeight::BOLD, p.ink)),
                    )
                    .child(actions),
            )
            .child(
                OverlayScroll::new(
                    SharedString::from(format!("market-detail-{}", item.id)),
                    p,
                    col()
                        .gap(dp(16.))
                        .when(!item.description.is_empty(), |d| {
                            d.child(
                                paragraph(item.description.clone(), 13., p.secondary)
                                    .flex_shrink_0(),
                            )
                            .child(p.divider())
                        })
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
                                    self.click(cx, move |s, _, cx| {
                                        s.marketplace_detail(&retry_id, cx)
                                    }),
                                )
                                .into_any_element()
                            } else {
                                paragraph(detail.prompt.clone(), 14., p.text)
                                    .flex_shrink_0()
                                    .into_any_element()
                            },
                        ),
                )
                .flex_1(),
            );
        let presentation = if narrow {
            crate::ui::ModalPresentation::Pane
        } else {
            crate::ui::ModalPresentation::Preview(origin)
        };
        Some(
            p.modal(
                "market-preview-backdrop",
                panel,
                self.click(cx, |s, _, cx| s.close_preview(cx)),
            )
            .show(layer, ("market-preview", &item.id), presentation, w),
        )
    }
    pub fn marketplace(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        if self
            .packs
            .market
            .needs_load(self.prefs.marketplace_dev_login.trim())
        {
            let view = cx.weak_entity();
            w.defer(cx, move |_, cx| {
                let _ = view.update(cx, |s, cx| {
                    if s.page == Page::Marketplace
                        && s.packs
                            .market
                            .needs_load(s.prefs.marketplace_dev_login.trim())
                    {
                        s.market_load(cx);
                    }
                });
            });
        }
        let p = self.p;
        let query = self.input_value("search", cx);
        self.packs.market.sync_view(&query);
        let search = self.input_search("search", self.t("marketplace.searchPlaceholder"), w, cx);
        if self.packs.market.catalog.signed_in {
            let me = self.prefs.marketplace_dev_login.clone();
            self.prefetch_avatar(&me, None, cx);
        }
        let columns: u16 = if self.prefs.stacked_row_layout || self.size.width < 820. {
            1
        } else if self.size.width < 1140. {
            2
        } else {
            3
        };
        let now = Instant::now();
        if self
            .packs
            .market
            .reorder
            .as_ref()
            .is_some_and(|motion| motion.remaining(now) == 0. || crate::capsule::reduced_motion())
        {
            self.packs.market.reorder = None;
        }
        let segments = p.segments("market-sort");
        let m = &self.packs.market;
        let login_btn = if m.catalog.signed_in {
            let login = self.prefs.marketplace_dev_login.trim().to_string();
            let text: SharedString = if login.is_empty() {
                self.t("settings.marketplace.github.signedIn")
            } else {
                format!("@{login}").into()
            };
            p.control("login")
                .h(dp(crate::ui::control_height::DEFAULT))
                .w(dp(156.))
                .px(dp(10.))
                .gap(dp(7.))
                .bg(p.surface)
                .overflow_hidden()
                .when(!login.is_empty(), |d| {
                    d.child(self.github_avatar(&login, 20.))
                })
                .child(p.truncated(text, 13., FontWeight::MEDIUM, p.ink).flex_1())
                .on_press(self.click(cx, |s, w, cx| s.sign_in(w, cx)))
        } else {
            p.button("login", self.t("marketplace.oauth.loginBtn"))
                .min_w(dp(132.))
                .on_press(self.click(cx, |s, w, cx| s.sign_in(w, cx)))
        };
        let page = col()
            .size_full()
            .gap(dp(19.))
            .child(
                row()
                    .items_start()
                    .gap(dp(8.))
                    .flex_wrap()
                    .flex_shrink_0()
                    .child(
                        p.heading("", self.t("marketplace.title"), self.t("marketplace.desc"))
                            .flex_1()
                            .min_w(dp(260.)),
                    )
                    .child(
                        row().flex_none().gap(dp(8.)).child(login_btn).child(
                            p.primary("upload", self.t("marketplace.uploadBtn"))
                                .on_press(self.click(cx, |s, w, cx| s.publish("", None, w, cx))),
                        ),
                    ),
            )
            .child(
                row()
                    .gap(dp(8.))
                    .flex_wrap()
                    .flex_shrink_0()
                    .child(div().flex_1().min_w(dp(190.)).child(search))
                    .child(
                        segments.track().flex_wrap().children(
                            [
                                (MarketTab::Popular, "marketplace.sortPopular"),
                                (MarketTab::Newest, "marketplace.sortNew"),
                                (MarketTab::Liked, "marketplace.sortLiked"),
                                (MarketTab::Mine, "marketplace.myPacks.buttonLabel"),
                            ]
                            .into_iter()
                            .map(|(tab, key)| {
                                segments
                                    .item(key, self.t(key), m.tab == tab)
                                    .on_press(self.click(cx, move |s, w, cx| {
                                        if s.packs.market.tab != tab {
                                            s.packs.market.switch_tab(
                                                tab,
                                                columns as usize,
                                                w.rem_size(),
                                            );
                                            cx.notify();
                                        }
                                    }))
                            }),
                        ),
                    ),
            );
        let refresh_error = m
            .has_cached_data()
            .then_some(m.error.as_ref())
            .flatten()
            .map(|raw| {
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
                let skel_rows =
                    crate::skeleton::fill_rows((self.size.height - 160.).max(440.), 220., 3, 10);
                return page.child(div().flex_1().min_h_0().overflow_hidden().child(
                    crate::skeleton::card_grid(
                        "market-skel",
                        p,
                        columns as usize,
                        (columns as usize) * skel_rows,
                        204.,
                    ),
                ));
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
            if m.tab.requires_login() && !m.catalog.signed_in {
                let (title, desc) = if m.tab == MarketTab::Mine {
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
                    if m.tab == MarketTab::Mine {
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
                        s.packs.market.tab = MarketTab::Popular;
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
            } else if m.tab == MarketTab::Mine {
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
            } else if m.tab == MarketTab::Liked {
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
                        s.packs.market.tab = MarketTab::Popular;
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
            let grid = uniform_list(
                "market-list",
                row_count,
                cx.processor(move |s, range: std::ops::Range<usize>, w, cx| {
                    let p = s.p;
                    let items = &s.packs.market.view;
                    let grid = s.packs.market.grid(cols, w.rem_size());
                    let mut behind = Vec::new();
                    let visible = range.start * cols..range.end * cols;
                    let first = range.start;
                    range
                        .map(|row_idx| {
                            let start = row_idx * cols;
                            let end = (start + cols).min(items.len());
                            // UniformList only supplies destination rows. Keep the departing
                            // cards once, on the first visible row, until they clear the viewport.
                            let departing = s
                                .packs
                                .market
                                .reorder
                                .as_ref()
                                .filter(|_| row_idx == first)
                                .into_iter()
                                .flat_map(|motion| motion.visible_before.iter().copied())
                                .filter(|i| !visible.contains(i));
                            div()
                                .relative()
                                .grid()
                                .grid_cols(columns)
                                .w_full()
                                .gap(dp(CARD_GAP))
                                .pb(dp(CARD_GAP))
                                .children(departing.chain(start..end).map(|idx| {
                                    let item = &items[idx];
                                    let id = item.id.clone();
                                    let installed = item.installed_in(&s.styles);
                                    let review_badge = (s.packs.market.tab == MarketTab::Mine)
                                        .then(|| s.packs.market.catalog.review(&item.id))
                                        .flatten()
                                        .map(|review| {
                                            let key = match review {
                                                Review::Approved => "desktop.reviewApproved",
                                                Review::Rejected => "desktop.reviewRejected",
                                                Review::Pending => "desktop.reviewPending",
                                            };
                                            (review, s.t(key))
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
                                                        Review::Approved => badge
                                                            .bg(p.green.opacity(0.14))
                                                            .text_color(p.green),
                                                        Review::Rejected => badge
                                                            .bg(p.red.opacity(0.14))
                                                            .text_color(p.red),
                                                        Review::Pending => {
                                                            badge.bg(p.subtle).text_color(p.blue)
                                                        }
                                                    })
                                                })
                                                .when(
                                                    installed
                                                        && s.packs.market.tab != MarketTab::Mine,
                                                    |r| {
                                                        r.child(
                                                            p.badge(s.t("desktop.installedBadge"))
                                                                .bg(p.subtle)
                                                                .text_color(p.blue)
                                                                .flex_shrink_0(),
                                                        )
                                                    },
                                                ),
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
                                    let card =
                                        p.card()
                                            .id(SharedString::from(format!("market-item-{id}")))
                                            .w_full()
                                            .h(dp(CARD_HEIGHT))
                                            .min_w_0()
                                            .justify_between()
                                            .overflow_hidden()
                                            .cursor_pointer()
                                            .when(
                                                s.packs.market.detail.as_ref().is_some_and(
                                                    |detail| detail.summary.id == item.id,
                                                ),
                                                |d| d.bg(p.subtle),
                                            )
                                            .hover(move |d| d.bg(p.surface))
                                            .active(move |d| d.bg(p.pressed_bg()))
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
                                                        .min_w(dp(56.))
                                                        .flex_shrink_0(),
                                                    )
                                                    .child(s.item_actions("card", item, cx)),
                                            )
                                            .on_press(s.click(cx, move |s, _, cx| {
                                                s.marketplace_detail(&id, cx)
                                            }));
                                    let key = item.id.clone();
                                    let weak = cx.weak_entity();
                                    let card = ListDeleteCollapse::new(
                                        SharedString::from(format!("withdraw-{key}")),
                                        s.packs.market.withdrawn.as_ref() == Some(&key),
                                        card,
                                        move |_, cx| {
                                            let _ = weak
                                                .update(cx, |s, cx| s.finish_withdrawal(&key, cx));
                                        },
                                    );
                                    if let Some(motion) = &s.packs.market.reorder {
                                        let slot = grid.slot(idx);
                                        let offset = motion.offset(&item.id, slot, now);
                                        let bounds = Bounds::new(slot + offset, grid.card);
                                        let overlaps =
                                            behind.iter().any(|other| bounds.intersects(other));
                                        behind.push(bounds);
                                        w.request_animation_frame();
                                        // Move before prepaint so the list clips the moving card
                                        // against the viewport at its current position.
                                        div()
                                            .relative()
                                            .min_w_0()
                                            .when_else(
                                                visible.contains(&idx),
                                                |d| d.left(offset.x).top(offset.y),
                                                |d| {
                                                    d.absolute()
                                                        .w(grid.card.width)
                                                        .h(grid.card.height)
                                                        .left(bounds.left())
                                                        .top(bounds.top() - grid.slot(start).y)
                                                },
                                            )
                                            .when(overlaps, |d| {
                                                d.occlude()
                                                    .rounded(radius::card())
                                                    .shadow(p.hint_shadow())
                                            })
                                            .child(card)
                                            .into_any_element()
                                    } else {
                                        crate::motion::stagger(idx, elapsed, w, card)
                                    }
                                }))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .with_item_height(dp(ROW_STRIDE).to_pixels(w.rem_size()));
            OverlayScroll::uniform("market-scroll", p, grid, m.scroll.clone())
                .flex_1()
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
    use super::{
        Item, Market, MarketplaceDetail, OAuthErrorKind, format_countdown, oauth_error_text,
    };
    use crate::locale::{LANGUAGES, Language};

    #[test]
    fn oauth_countdown_formatting_error_mapping_and_locales() {
        assert_eq!(format_countdown(0), "00:00");
        assert_eq!(format_countdown(59), "00:59");
        assert_eq!(format_countdown(900), "15:00");
        assert_eq!(format_countdown(3661), "1:01:01");

        for &(code, _) in LANGUAGES {
            let lang = Language::new(code);
            for key in [
                "marketplace.oauth.cancelConfirmTitle",
                "marketplace.oauth.cancelConfirmBody",
                "marketplace.oauth.cancelConfirmKeep",
                "marketplace.oauth.cancelConfirmStop",
                "marketplace.oauth.expiresIn",
                "marketplace.oauth.denied",
                "marketplace.oauth.cancelled",
                "desktop.oauthExpired",
            ] {
                let text = lang
                    .find(key)
                    .unwrap_or_else(|| panic!("missing {key} for {code}"));
                assert!(!text.trim().is_empty(), "empty {key} for {code}");
            }
            let expires = lang.fmt("marketplace.oauth.expiresIn", &[("time", "14:59".into())]);
            let widest = lang.fmt("marketplace.oauth.expiresIn", &[("time", "8:88:88".into())]);
            assert!(
                expires.contains("14:59"),
                "missing time placeholder replacement for {code}: {expires}"
            );
            assert!(
                widest.contains("8:88:88") && widest.len() >= expires.len(),
                "widest countdown template must cover normal countdown for {code}: {widest} vs {expires}"
            );
            let denied = oauth_error_text(lang, OAuthErrorKind::Denied, "raw");
            assert_ne!(denied.as_ref(), "raw");
            let custom = oauth_error_text(lang, OAuthErrorKind::Other, "raw err");
            assert_eq!(custom.as_ref(), "raw err");
        }
    }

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
    fn reversing_a_long_market_keeps_the_original_visible_cards_during_motion() {
        use gpui::px;
        let grid = super::CardGrid::new(2, px(726.), px(16.));
        let mut items = (0..12)
            .map(|i| pack(&format!("p{i}"), "Pack", "", i))
            .collect::<Vec<_>>();
        let start = std::time::Instant::now();
        let mut motion =
            super::Reorder::begin(&items, grid, gpui::Point::default(), px(504.), None, start);
        motion.duration_ms = 160.;
        items.reverse();
        motion.index_visible(&items);
        let departing = motion
            .visible_before
            .iter()
            .map(|i| items[*i].id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(departing, ["p5", "p4", "p3", "p2", "p1", "p0"]);
        for ms in [0, 20, 40, 80, 120, 160] {
            let now = start + std::time::Duration::from_millis(ms);
            let departing = grid.slot(7) + motion.offset("p4", grid.slot(7), now);
            let incoming = grid.slot(0) + motion.offset("p11", grid.slot(0), now);
            assert_eq!(departing.x, incoming.x);
            assert!((incoming.y - departing.y - px(220.)).abs() < px(0.01));
        }
    }

    #[test]
    fn sorting_moves_the_same_card_across_rows_then_returns_it_to_its_slot() {
        use super::{MarketTab, Reorder};
        use gpui::{Point, point, px};
        use std::time::{Duration, Instant};
        let mut market = Market::default();
        market.catalog.items = vec![
            pack("old", "Popular", "2026-01-01T00:00:00Z", 9),
            pack("new", "New", "2026-02-01T00:00:00Z", 2),
        ];
        market.sync_view("");
        assert_eq!(market.view[0].id, "old");
        let start = Instant::now();
        let top = Point::default();
        let lower = point(px(0.), px(220.));
        let grid = super::CardGrid::new(1, px(360.), px(16.));
        let mut motion =
            Reorder::begin(&market.view, grid, Point::default(), px(504.), None, start);
        motion.duration_ms = 160.;
        market.tab = MarketTab::Newest;
        market.sync_view("");
        assert_eq!(market.view[0].id, "new");
        assert_eq!(motion.offset("new", top, start), lower);
        assert_eq!(motion.offset("old", lower, start), top - lower);
        let moved = motion.offset("new", top, start + Duration::from_millis(40));
        assert!(moved.y > px(0.) && moved.y < lower.y);
        assert_eq!(
            motion.offset("new", top, start + Duration::from_secs(5)),
            top
        );
    }

    #[test]
    fn marketplace_detail_expands_optimistically_then_uses_cache() {
        let mut market = Market::default();
        market
            .catalog
            .items
            .push(pack("p1", "智能分项作业", "2026-03-01T00:00:00Z", 12));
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
        let cached = market
            .detail
            .as_ref()
            .expect("cached preview opens immediately");
        assert_eq!(cached.prompt, "Loaded full prompt");
    }
}
