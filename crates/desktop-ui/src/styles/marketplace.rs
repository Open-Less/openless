use super::*;
use crate::shell::Page;
use openless_core::{
    MarketplaceDetail, MarketplaceListItem as Item, MarketplaceQuery, OAuthDeviceFlow,
    OAuthPollResult,
};
use std::{
    collections::HashSet,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OAuthErrorKind {
    Expired,
    Denied,
    Cancelled,
    Other,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum OAuthPhase {
    #[default]
    Idle,
    Starting,
    Waiting {
        flow: OAuthDeviceFlow,
        expires_at: Instant,
        interval_secs: u64,
    },
    Authorized {
        login: String,
    },
    Error {
        kind: OAuthErrorKind,
        message: SharedString,
    },
}

#[derive(Debug, PartialEq, Eq)]
enum CountdownTick {
    Ignore,
    Unchanged,
    Updated(u64),
    Expired(String),
}

#[derive(Default)]
struct OAuthAttempt {
    cancelled: AtomicBool,
    flow_id: Mutex<Option<String>>,
}

impl OAuthAttempt {
    fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn mark_cancelled(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    fn set_flow_id(&self, id: String) {
        *self.flow_id.lock().unwrap_or_else(|e| e.into_inner()) = Some(id);
    }

    fn take_flow_id(&self) -> Option<String> {
        self.flow_id
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }
}

fn remaining_seconds(expires_at: Instant, now: Instant) -> u64 {
    if now >= expires_at {
        return 0;
    }
    let rem = expires_at.saturating_duration_since(now);
    rem.as_millis().div_ceil(1000) as u64
}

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

fn classify_oauth_error(message: &str) -> OAuthErrorKind {
    match message {
        "__EXPIRED__" | "OAuth 设备码已过期，请重新发起登录" => {
            OAuthErrorKind::Expired
        }
        "GitHub authorization was denied" => OAuthErrorKind::Denied,
        "OAuth 登录已取消，请重新发起登录" => OAuthErrorKind::Cancelled,
        _ => OAuthErrorKind::Other,
    }
}

fn oauth_error_text(
    lang: crate::locale::Language,
    kind: OAuthErrorKind,
    raw: &SharedString,
) -> SharedString {
    match kind {
        OAuthErrorKind::Expired => lang.t("desktop.oauthExpired"),
        OAuthErrorKind::Denied => lang.t("marketplace.oauth.denied"),
        OAuthErrorKind::Cancelled => lang.t("marketplace.oauth.cancelled"),
        OAuthErrorKind::Other => raw.clone(),
    }
}

#[derive(Default)]
struct OAuthState {
    generation: u64,
    phase: OAuthPhase,
    remaining_secs: Option<u64>,
    last_expired_flow: Option<(u64, String)>,
    poll_in_flight: bool,
    attempt: Option<Arc<OAuthAttempt>>,
    poll_task: Option<Task<()>>,
    countdown_task: Option<Task<()>>,
}

impl OAuthState {
    fn is_active(&self) -> bool {
        matches!(
            self.phase,
            OAuthPhase::Starting | OAuthPhase::Waiting { .. }
        )
    }

    fn drop_tasks(&mut self) {
        self.poll_task = None;
        self.countdown_task = None;
    }

    fn begin(&mut self) -> Option<(u64, Arc<OAuthAttempt>)> {
        if self.is_active() {
            return None;
        }
        self.drop_tasks();
        self.generation = self.generation.wrapping_add(1);
        self.phase = OAuthPhase::Starting;
        self.remaining_secs = None;
        self.last_expired_flow = None;
        self.poll_in_flight = false;
        let attempt = OAuthAttempt::new();
        self.attempt = Some(attempt.clone());
        Some((self.generation, attempt))
    }

    fn on_flow_started(&mut self, epoch: u64, flow: OAuthDeviceFlow, now: Instant) -> bool {
        if self.generation != epoch || !matches!(self.phase, OAuthPhase::Starting) {
            return false;
        }
        let expires_in = flow.expires_in_secs.min(3600);
        if expires_in == 0 {
            self.drop_tasks();
            self.attempt = None;
            self.remaining_secs = Some(0);
            self.phase = OAuthPhase::Error {
                kind: OAuthErrorKind::Expired,
                message: "__EXPIRED__".into(),
            };
            return false;
        }
        let interval_secs = flow.interval_secs.clamp(1, 60);
        let expires_at = now + Duration::from_secs(expires_in);
        self.remaining_secs = Some(expires_in);
        self.phase = OAuthPhase::Waiting {
            flow,
            expires_at,
            interval_secs,
        };
        true
    }

    fn on_start_failed(&mut self, epoch: u64, message: String) -> bool {
        if self.generation != epoch || !matches!(self.phase, OAuthPhase::Starting) {
            return false;
        }
        self.drop_tasks();
        self.attempt = None;
        self.remaining_secs = None;
        self.phase = OAuthPhase::Error {
            kind: classify_oauth_error(&message),
            message: message.into(),
        };
        true
    }

    fn on_slow_down(&mut self, epoch: u64) -> Option<u64> {
        if self.generation != epoch {
            return None;
        }
        if let OAuthPhase::Waiting { interval_secs, .. } = &mut self.phase {
            *interval_secs = interval_secs.saturating_add(5).min(60);
            return Some(*interval_secs);
        }
        None
    }

    fn tick_countdown(&mut self, epoch: u64, now: Instant) -> CountdownTick {
        self.tick_countdown_inner(epoch, now, true)
    }

    fn tick_countdown_inner(
        &mut self,
        epoch: u64,
        now: Instant,
        drop_idle_poll: bool,
    ) -> CountdownTick {
        if self.generation != epoch {
            return CountdownTick::Ignore;
        }
        let OAuthPhase::Waiting {
            flow, expires_at, ..
        } = &self.phase
        else {
            return CountdownTick::Ignore;
        };
        let rem = remaining_seconds(*expires_at, now);
        if rem == 0 {
            let flow_id = flow.flow_id.clone();
            self.last_expired_flow = Some((epoch, flow_id.clone()));
            self.remaining_secs = Some(0);
            self.phase = OAuthPhase::Error {
                kind: OAuthErrorKind::Expired,
                message: "__EXPIRED__".into(),
            };
            if drop_idle_poll && !self.poll_in_flight {
                self.poll_task = None;
            } else if !drop_idle_poll {
                self.countdown_task = None;
            }
            return CountdownTick::Expired(flow_id);
        }
        if self.remaining_secs != Some(rem) {
            self.remaining_secs = Some(rem);
            CountdownTick::Updated(rem)
        } else {
            CountdownTick::Unchanged
        }
    }

    fn on_poll_authorized(&mut self, epoch: u64, flow_id: &str, login: String) -> bool {
        if self.generation != epoch {
            return false;
        }
        let matches_waiting =
            matches!(&self.phase, OAuthPhase::Waiting { flow, .. } if flow.flow_id == flow_id);
        let matches_expired = self
            .last_expired_flow
            .as_ref()
            .is_some_and(|(g, id)| *g == epoch && id == flow_id);
        if !matches_waiting && !matches_expired {
            return false;
        }
        self.phase = OAuthPhase::Authorized { login };
        self.remaining_secs = None;
        self.last_expired_flow = None;
        self.poll_in_flight = false;
        self.attempt = None;
        self.countdown_task = None;
        true
    }

    fn on_poll_error(&mut self, epoch: u64, flow_id: &str, message: String) -> bool {
        if self.generation != epoch {
            return false;
        }
        let matches_waiting =
            matches!(&self.phase, OAuthPhase::Waiting { flow, .. } if flow.flow_id == flow_id);
        if !matches_waiting {
            return false;
        }
        self.phase = OAuthPhase::Error {
            kind: classify_oauth_error(&message),
            message: message.into(),
        };
        self.remaining_secs = None;
        self.last_expired_flow = None;
        self.poll_in_flight = false;
        self.attempt = None;
        self.countdown_task = None;
        true
    }

    fn cancel_by_user(&mut self, epoch: u64) -> Option<Option<String>> {
        if self.generation != epoch {
            return None;
        }
        let flow_id = self
            .attempt
            .take()
            .and_then(|attempt| {
                attempt.mark_cancelled();
                attempt.take_flow_id()
            })
            .or_else(|| match &self.phase {
                OAuthPhase::Waiting { flow, .. } => Some(flow.flow_id.clone()),
                _ => self
                    .last_expired_flow
                    .as_ref()
                    .filter(|(g, _)| *g == epoch)
                    .map(|(_, id)| id.clone()),
            });
        self.generation = self.generation.wrapping_add(1);
        self.phase = OAuthPhase::Idle;
        self.remaining_secs = None;
        self.last_expired_flow = None;
        self.poll_in_flight = false;
        self.drop_tasks();
        Some(flow_id)
    }

    /// Clears state when the modal is already gone, dropping only the sibling task handle
    /// so the currently executing task never drops itself mid-update.
    fn finish_modal_closed(&mut self, epoch: u64, from_countdown: bool) -> Option<String> {
        if self.generation != epoch {
            return None;
        }
        self.generation = self.generation.wrapping_add(1);
        let flow_id = self.attempt.take().and_then(|attempt| {
            attempt.mark_cancelled();
            attempt.take_flow_id()
        });
        self.phase = OAuthPhase::Idle;
        self.remaining_secs = None;
        self.last_expired_flow = None;
        self.poll_in_flight = false;
        if from_countdown {
            self.poll_task = None;
        } else {
            self.countdown_task = None;
        }
        flow_id
    }
}

pub struct Market {
    tab: usize,
    scroll: UniformListScrollHandle,
    withdrawing: Option<String>,
    withdrawn: Option<String>,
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
    oauth: OAuthState,
    upload: Option<String>,
}

impl Default for Market {
    fn default() -> Self {
        Self {
            tab: 0,
            scroll: UniformListScrollHandle::default(),
            withdrawing: None,
            withdrawn: None,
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
            oauth: OAuthState::default(),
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
                let (items, auth) = tokio::join!(service.list(search), core.github_auth_status());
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
                            .action(
                                crate::notifications::NotifAction::primary(
                                    use_now.label,
                                    use_now.callback,
                                ),
                            );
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
                            .action(
                                crate::notifications::NotifAction::primary(
                                    retry.label,
                                    retry.callback,
                                ),
                            );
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
            openless_application::desktop_files::publish(&path, &data)?;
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

    fn cancel_oauth_sign_in(&mut self, epoch: u64, serial: u64, cx: &mut Context<Self>) {
        let Some(flow_id) = self.packs.market.oauth.cancel_by_user(epoch) else {
            return;
        };
        if let Some(id) = flow_id {
            let service = self.desktop.core.clone();
            tokio::spawn(async move {
                let _ = service.github_cancel_device_flow(Some(id)).await;
            });
        }
        if self.modal_id() == serial && self.ui.dialog_visible() {
            self.confirmed(cx);
        } else {
            cx.notify();
        }
    }

    fn spawn_oauth_tasks(
        &mut self,
        epoch: u64,
        serial: u64,
        attempt: Arc<OAuthAttempt>,
        for_sync: bool,
        cx: &mut Context<Self>,
    ) {
        let OAuthPhase::Waiting {
            flow,
            expires_at,
            interval_secs,
        } = &self.packs.market.oauth.phase
        else {
            return;
        };
        let (flow_id, expires_at, mut interval_secs) =
            (flow.flow_id.clone(), *expires_at, *interval_secs);
        let service = self.desktop.core.clone();
        let countdown_service = service.clone();
        let countdown_attempt = attempt.clone();
        let countdown_task = cx.spawn(async move |view, cx| {
            loop {
                let rem = expires_at.saturating_duration_since(Instant::now());
                let sleep = if rem.is_zero() {
                    Duration::ZERO
                } else {
                    let sub_sec = rem.as_millis() % 1000;
                    let step_ms = if sub_sec == 0 { 1000 } else { sub_sec };
                    Duration::from_millis(step_ms as u64).min(rem)
                };
                if !sleep.is_zero() {
                    Timer::after(sleep).await;
                }
                let Ok(outcome) = view.update(cx, |s, cx| {
                    if s.modal_id() != serial || !s.ui.dialog_visible() {
                        if let Some(id) = s.packs.market.oauth.finish_modal_closed(epoch, true) {
                            let stop = countdown_service.clone();
                            tokio::spawn(async move {
                                let _ = stop.github_cancel_device_flow(Some(id)).await;
                            });
                        }
                        return None;
                    }
                    let tick = s.packs.market.oauth.tick_countdown(epoch, Instant::now());
                    match tick {
                        CountdownTick::Ignore => None,
                        CountdownTick::Unchanged => Some(false),
                        CountdownTick::Updated(_) => {
                            cx.notify();
                            Some(false)
                        }
                        CountdownTick::Expired(_) => {
                            let cancel_id = if !s.packs.market.oauth.poll_in_flight {
                                countdown_attempt.take_flow_id()
                            } else {
                                None
                            };
                            if let Some(id) = cancel_id {
                                let stop = countdown_service.clone();
                                tokio::spawn(async move {
                                    let _ = stop.github_cancel_device_flow(Some(id)).await;
                                });
                            }
                            s.sync_close_guard(cx);
                            s.dialog_options(440., false, true);
                            cx.notify();
                            Some(true)
                        }
                    }
                }) else {
                    break;
                };
                match outcome {
                    Some(false) => continue,
                    _ => break,
                }
            }
        });
        let poll_task = cx.spawn(async move |view, cx| {
            loop {
                let rem = expires_at.saturating_duration_since(Instant::now());
                let sleep = Duration::from_secs(interval_secs.clamp(1, 60)).min(rem);
                if !sleep.is_zero() {
                    Timer::after(sleep).await;
                }
                let Ok(step) = view.update(cx, |s, cx| {
                    if attempt.is_cancelled() || s.packs.market.oauth.generation != epoch {
                        return 0u8;
                    }
                    if s.modal_id() != serial || !s.ui.dialog_visible() {
                        if let Some(id) = s.packs.market.oauth.finish_modal_closed(epoch, false) {
                            let stop = service.clone();
                            tokio::spawn(async move {
                                let _ = stop.github_cancel_device_flow(Some(id)).await;
                            });
                        }
                        return 0u8;
                    }
                    if Instant::now() >= expires_at {
                        if matches!(s.packs.market.oauth.phase, OAuthPhase::Waiting { .. }) {
                            let _ = s.packs.market.oauth.tick_countdown_inner(
                                epoch,
                                Instant::now(),
                                false,
                            );
                            s.sync_close_guard(cx);
                            s.dialog_options(440., false, true);
                            cx.notify();
                        }
                        if let Some(id) = attempt.take_flow_id() {
                            let stop = service.clone();
                            tokio::spawn(async move {
                                let _ = stop.github_cancel_device_flow(Some(id)).await;
                            });
                        }
                        return 0u8;
                    }
                    s.packs.market.oauth.poll_in_flight = true;
                    1u8
                }) else {
                    break;
                };
                if step == 0 {
                    break;
                }
                let poll_service = service.clone();
                let poll_id = flow_id.clone();
                let result = match tokio::spawn(async move {
                    poll_service.github_poll_device_flow(poll_id).await
                })
                .await
                {
                    Ok(Ok(r)) => r,
                    Ok(Err(error)) => OAuthPollResult::Error {
                        message: error.to_string(),
                    },
                    Err(_) => break,
                };
                let Ok(keep_polling) = view.update(cx, |s, cx| {
                    if s.packs.market.oauth.generation == epoch {
                        s.packs.market.oauth.poll_in_flight = false;
                    }
                    if attempt.is_cancelled() || s.packs.market.oauth.generation != epoch {
                        return false;
                    }
                    if s.modal_id() != serial || !s.ui.dialog_visible() {
                        let cancel_id = s.packs.market.oauth.finish_modal_closed(epoch, false);
                        if !matches!(result, OAuthPollResult::Authorized { .. })
                            && let Some(id) = cancel_id
                        {
                            let stop = service.clone();
                            tokio::spawn(async move {
                                let _ = stop.github_cancel_device_flow(Some(id)).await;
                            });
                        }
                        return false;
                    }
                    match result {
                        OAuthPollResult::Pending => {
                            if Instant::now() >= expires_at {
                                let _ = s.packs.market.oauth.tick_countdown_inner(
                                    epoch,
                                    Instant::now(),
                                    false,
                                );
                                if let Some(id) = attempt.take_flow_id() {
                                    let stop = service.clone();
                                    tokio::spawn(async move {
                                        let _ = stop.github_cancel_device_flow(Some(id)).await;
                                    });
                                }
                                s.sync_close_guard(cx);
                                s.dialog_options(440., false, true);
                                cx.notify();
                                return false;
                            }
                            true
                        }
                        OAuthPollResult::SlowDown => {
                            if let Some(next_interval) = s.packs.market.oauth.on_slow_down(epoch) {
                                interval_secs = next_interval;
                            }
                            if Instant::now() >= expires_at {
                                let _ = s.packs.market.oauth.tick_countdown_inner(
                                    epoch,
                                    Instant::now(),
                                    false,
                                );
                                if let Some(id) = attempt.take_flow_id() {
                                    let stop = service.clone();
                                    tokio::spawn(async move {
                                        let _ = stop.github_cancel_device_flow(Some(id)).await;
                                    });
                                }
                                s.sync_close_guard(cx);
                                s.dialog_options(440., false, true);
                                cx.notify();
                                return false;
                            }
                            true
                        }
                        OAuthPollResult::Authorized { login } => {
                            attempt.take_flow_id();
                            if s.packs.market.oauth.on_poll_authorized(
                                epoch,
                                &flow_id,
                                login.clone(),
                            ) {
                                s.confirmed(cx);
                                s.prefetch_avatar(&login, None, cx);
                                s.edit("/marketplaceDevLogin", login.clone(), cx);
                                s.packs.market.signed_in = true;
                                if for_sync {
                                    s.configure_official(cx);
                                } else {
                                    s.refresh_cloud(cx);
                                }
                                s.toast(
                                    s.lang
                                        .fmt("marketplace.oauth.successAs", &[("login", login)]),
                                    false,
                                    cx,
                                );
                                if s.page == Page::Marketplace {
                                    s.market_load(cx);
                                }
                            }
                            false
                        }
                        OAuthPollResult::Error { message } => {
                            if let Some(id) = attempt.take_flow_id() {
                                let stop = service.clone();
                                tokio::spawn(async move {
                                    let _ = stop.github_cancel_device_flow(Some(id)).await;
                                });
                            }
                            if s.packs.market.oauth.on_poll_error(epoch, &flow_id, message) {
                                s.sync_close_guard(cx);
                                s.dialog_options(440., false, true);
                                cx.notify();
                            }
                            false
                        }
                    }
                }) else {
                    break;
                };
                if !keep_polling {
                    break;
                }
            }
        });
        self.packs.market.oauth.countdown_task = Some(countdown_task);
        self.packs.market.oauth.poll_task = Some(poll_task);
    }

    pub fn sign_in(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.begin_sign_in(w, cx, false);
    }

    pub(crate) fn sign_in_for_sync(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.begin_sign_in(w, cx, true);
    }

    fn begin_sign_in(&mut self, w: &mut Window, cx: &mut Context<Self>, for_sync: bool) {
        if self.packs.market.oauth.is_active() || self.ui.dialog_visible() {
            return;
        }
        let Some((epoch, attempt)) = self.packs.market.oauth.begin() else {
            return;
        };
        let service = self.desktop.core.clone();
        self.dialog(
            crate::actions::DialogSpec::new(
                self.t("marketplace.oauth.title"),
                "",
                self.t("marketplace.oauth.openBrowserBtn"),
            ),
            w,
            cx,
            move |s, _, w, cx| match &s.packs.market.oauth.phase {
                OAuthPhase::Waiting { flow, .. }
                    if flow.verification_uri.starts_with("https://") =>
                {
                    cx.open_url(&flow.verification_uri);
                }
                OAuthPhase::Error { .. } => {
                    s.confirmed(cx);
                    s.begin_sign_in(w, cx, for_sync);
                }
                _ => {}
            },
        );
        let serial = self.modal_id();
        self.dialog_options(440., false, false);
        self.dialog_close_guard(crate::actions::CloseGuardSpec {
            title: self.t("marketplace.oauth.cancelConfirmTitle"),
            message: self.t("marketplace.oauth.cancelConfirmBody"),
            keep_label: self.t("marketplace.oauth.cancelConfirmKeep"),
            stop_label: self.t("marketplace.oauth.cancelConfirmStop"),
            active: std::rc::Rc::new(|s| s.packs.market.oauth.is_active()),
            on_stop: std::rc::Rc::new(move |s, _, cx| s.cancel_oauth_sign_in(epoch, serial, cx)),
        });
        self.dialog_content(move |s, cx| {
            let p = s.p;
            let inner = match &s.packs.market.oauth.phase {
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
                OAuthPhase::Waiting { flow, .. } => {
                    let code = flow.user_code.clone();
                    let rem = s
                        .packs
                        .market
                        .oauth
                        .remaining_secs
                        .unwrap_or_else(|| flow.expires_in_secs.min(3600));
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
                    let copy_key = format!("oauth-code:{serial}");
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
                                            s.copy_for(copy_key.clone(), code.clone(), cx)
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
        let stop = service.clone();
        let attempt_for_drop = attempt.clone();
        self.on_cancel(move || {
            attempt_for_drop.mark_cancelled();
            if let Some(id) = attempt_for_drop.take_flow_id() {
                tokio::spawn(async move {
                    let _ = stop.github_cancel_device_flow(Some(id)).await;
                });
            }
        });
        cx.spawn(async move |view, cx| {
            let service_for_start = service.clone();
            let attempt_for_start = attempt.clone();
            let operation = tokio::spawn(async move {
                let res = service_for_start.github_start_device_flow().await;
                if let Ok(ref flow) = res {
                    if attempt_for_start.is_cancelled() {
                        let _ = service_for_start
                            .github_cancel_device_flow(Some(flow.flow_id.clone()))
                            .await;
                        return Err(anyhow::anyhow!("cancelled"));
                    }
                    attempt_for_start.set_flow_id(flow.flow_id.clone());
                    if attempt_for_start.is_cancelled()
                        && let Some(id) = attempt_for_start.take_flow_id()
                    {
                        let _ = service_for_start.github_cancel_device_flow(Some(id)).await;
                        return Err(anyhow::anyhow!("cancelled"));
                    }
                }
                res.map_err(anyhow::Error::from)
            });
            let result = operation.await.map_err(anyhow::Error::from).and_then(|r| r);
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
                            s.dialog_options(440., false, true);
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            let now = Instant::now();
            let Ok(active) = view.update(cx, |s, cx| {
                let stale = attempt.is_cancelled() || s.packs.market.oauth.generation != epoch;
                let closed = s.modal_id() != serial || !s.ui.dialog_visible();
                if stale || closed {
                    if !stale {
                        let _ = s.packs.market.oauth.finish_modal_closed(epoch, true);
                    }
                    return false;
                }
                if !s.packs.market.oauth.on_flow_started(epoch, flow, now) {
                    s.sync_close_guard(cx);
                    s.dialog_options(440., false, true);
                    cx.notify();
                    return false;
                }
                s.dialog_options(440., false, true);
                if for_sync
                    && let OAuthPhase::Waiting { flow, .. } = &s.packs.market.oauth.phase
                    && flow.verification_uri.starts_with("https://")
                {
                    cx.open_url(&flow.verification_uri);
                }
                s.spawn_oauth_tasks(epoch, serial, attempt.clone(), for_sync, cx);
                cx.notify();
                true
            }) else {
                attempt.mark_cancelled();
                if let Some(id) = attempt.take_flow_id() {
                    let _ = tokio::spawn(async move {
                        let _ = service.github_cancel_device_flow(Some(id)).await;
                    })
                    .await;
                }
                return;
            };
            if !active {
                attempt.mark_cancelled();
                if let Some(id) = attempt.take_flow_id() {
                    let _ = tokio::spawn(async move {
                        let _ = service.github_cancel_device_flow(Some(id)).await;
                    })
                    .await;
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
    }
    fn finish_withdrawal(&mut self, id: &str, cx: &mut Context<Self>) {
        let market = &mut self.packs.market;
        if market.withdrawn.as_deref() != Some(id) {
            return;
        }
        market.withdrawn = None;
        market.my_packs.retain(|pack| pack.id != id);
        market.items.retain(|pack| pack.id != id);
        market.mine.remove(id);
        market.liked.remove(id);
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
            || !market.signed_in
            || market.tab != 3
            || !market.my_packs.iter().any(|pack| pack.id == id)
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
                    s.toast(error.to_string(), true, cx);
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
                s.toast(s.t("marketplace.detail.withdrawSuccess"), false, cx);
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
            market.tab == 3,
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
            .occlude()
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
            .on_click(|_, _, cx| cx.stop_propagation())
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
                .when_else(
                    narrow,
                    |d| d.pl(dp(crate::shell::SIDEBAR_WIDTH_DP)),
                    |d| d.child(layer.scrim(black().opacity(if p.dark { 0.48 } else { 0.26 }), w)),
                )
                .child(layer.panel.show(
                    ("market-preview", &item.id),
                    if narrow {
                        crate::motion::Effect::Section(1)
                    } else {
                        crate::motion::Effect::Preview(f32::from(origin.x), f32::from(origin.y))
                    },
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
                && !m.oauth.is_active()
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
                            && !m.oauth.is_active()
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
                    .gap(dp(8.))
                    .flex_wrap()
                    .flex_shrink_0()
                    .child(
                        p.heading("", self.t("marketplace.title"), self.t("marketplace.desc"))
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
                    .flex_wrap()
                    .flex_shrink_0()
                    .child(div().flex_1().min_w(dp(190.)).child(search))
                    .child(
                        segments.track().flex_wrap().children(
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
                                            s.packs
                                                .market
                                                .scroll
                                                .scroll_to_item(0, ScrollStrategy::Top);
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
            let grid = uniform_list(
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
                                    let card =
                                        p.card()
                                            .id(("market-item", idx))
                                            .w_full()
                                            .h(dp(204.))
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
                                    let card = crate::motion::stagger(idx, elapsed, w, card);
                                    let key = item.id.clone();
                                    let weak = cx.weak_entity();
                                    ListDeleteCollapse::new(
                                        SharedString::from(format!("withdraw-{key}")),
                                        s.packs.market.withdrawn.as_ref() == Some(&key),
                                        card,
                                        move |_, cx| {
                                            let _ = weak
                                                .update(cx, |s, cx| s.finish_withdrawal(&key, cx));
                                        },
                                    )
                                }))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .with_item_height(dp(220.).to_pixels(w.rem_size()));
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
        CountdownTick, Duration, HashSet, Instant, Item, Market, MarketplaceDetail,
        OAuthDeviceFlow, OAuthErrorKind, OAuthPhase, OAuthState, build_market_view,
        classify_oauth_error, format_countdown, oauth_error_text,
    };
    use crate::locale::{LANGUAGES, Language};

    fn flow(id: &str, expires_in_secs: u64, interval_secs: u64) -> OAuthDeviceFlow {
        OAuthDeviceFlow {
            flow_id: id.into(),
            user_code: "ABCD-EFGH".into(),
            verification_uri: "https://github.com/login/device".into(),
            expires_in_secs,
            interval_secs,
        }
    }

    #[test]
    fn oauth_state_blocks_reentry_preserves_countdown_and_handles_expiry_race() {
        let mut oauth = OAuthState::default();
        assert!(!oauth.is_active());

        // Rapid double trigger is ignored once Starting.
        let (epoch1, attempt1) = oauth.begin().expect("first begin succeeds");
        assert!(oauth.is_active());
        assert!(oauth.begin().is_none());

        let t0 = Instant::now();
        assert!(oauth.on_flow_started(epoch1, flow("f1", 900, 5), t0));
        assert!(oauth.is_active());
        assert!(oauth.begin().is_none());
        assert_eq!(oauth.remaining_secs, Some(900));

        // Countdown updates without resetting flow or interval.
        assert_eq!(
            oauth.tick_countdown(epoch1, t0 + Duration::from_secs(10)),
            CountdownTick::Updated(890)
        );
        assert_eq!(
            oauth.tick_countdown(epoch1, t0 + Duration::from_secs(10)),
            CountdownTick::Unchanged
        );
        assert_eq!(oauth.on_slow_down(epoch1), Some(10));

        // Stale epoch events cannot mutate the active flow.
        assert!(!oauth.on_start_failed(epoch1.wrapping_sub(1), "stale".into()));
        assert!(!oauth.on_poll_error(epoch1, "wrong-flow", "stale".into()));
        assert!(oauth.is_active());

        // Countdown reaching expiry transitions to Expired while preserving
        // an in-flight Authorized callback for the same uncancelled flow_id.
        oauth.poll_in_flight = true;
        assert_eq!(
            oauth.tick_countdown(epoch1, t0 + Duration::from_secs(900)),
            CountdownTick::Expired("f1".into())
        );
        assert!(!oauth.is_active());
        assert!(matches!(
            oauth.phase,
            OAuthPhase::Error {
                kind: OAuthErrorKind::Expired,
                ..
            }
        ));
        assert!(oauth.on_poll_authorized(epoch1, "f1", "octocat".into()));
        assert_eq!(
            oauth.phase,
            OAuthPhase::Authorized {
                login: "octocat".into()
            }
        );
        assert!(!attempt1.is_cancelled());
    }

    #[test]
    fn oauth_explicit_cancel_rejects_late_callbacks_and_isolates_next_attempt() {
        let mut oauth = OAuthState::default();
        let (epoch1, attempt1) = oauth.begin().expect("begin 1");
        let t0 = Instant::now();
        assert!(oauth.on_flow_started(epoch1, flow("f1", 600, 5), t0));
        attempt1.set_flow_id("f1".into());

        // Explicit cancel marks attempt cancelled and returns exact flow_id.
        assert_eq!(oauth.cancel_by_user(epoch1), Some(Some("f1".into())));
        assert!(attempt1.is_cancelled());
        assert!(!oauth.is_active());

        // Late callbacks from cancelled attempt 1 are strictly rejected.
        assert!(!oauth.on_poll_authorized(epoch1, "f1", "stale-user".into()));
        assert!(!oauth.on_poll_error(epoch1, "f1", "GitHub authorization was denied".into()));
        assert_eq!(oauth.cancel_by_user(epoch1), None);

        // Immediately starting attempt 2 is completely isolated from attempt 1.
        let (epoch2, attempt2) = oauth.begin().expect("begin 2");
        assert_ne!(epoch1, epoch2);
        assert!(!attempt2.is_cancelled());
        assert!(!oauth.on_flow_started(epoch1, flow("f1-late", 600, 5), t0));
        assert!(oauth.on_flow_started(epoch2, flow("f2", 600, 5), t0));
        assert!(oauth.on_poll_error(epoch2, "f2", "GitHub authorization was denied".into()));
        assert!(matches!(
            oauth.phase,
            OAuthPhase::Error {
                kind: OAuthErrorKind::Denied,
                ..
            }
        ));
        assert!(!oauth.is_active());

        // Zero-expiry flow fails closed immediately as Expired.
        let (epoch3, _) = oauth.begin().expect("begin 3");
        assert!(!oauth.on_flow_started(epoch3, flow("f3", 0, 5), t0));
        assert!(matches!(
            oauth.phase,
            OAuthPhase::Error {
                kind: OAuthErrorKind::Expired,
                ..
            }
        ));
    }

    #[test]
    fn oauth_cancel_before_flow_id_marks_attempt_without_returning_wildcard_cancel() {
        let mut oauth = OAuthState::default();
        let (epoch, attempt) = oauth.begin().expect("begin starting");
        // Cancel while start_device_flow is still in flight returns None flow_id
        // (never wildcard cancel_device_flow(None)), and sets attempt.cancelled.
        assert_eq!(oauth.cancel_by_user(epoch), Some(None));
        assert!(attempt.is_cancelled());
        assert!(!oauth.on_flow_started(epoch, flow("late-id", 600, 5), Instant::now()));
    }

    #[test]
    fn oauth_countdown_formatting_error_mapping_and_locales() {
        assert_eq!(format_countdown(0), "00:00");
        assert_eq!(format_countdown(59), "00:59");
        assert_eq!(format_countdown(900), "15:00");
        assert_eq!(format_countdown(3661), "1:01:01");

        assert_eq!(classify_oauth_error("__EXPIRED__"), OAuthErrorKind::Expired);
        assert_eq!(
            classify_oauth_error("OAuth 设备码已过期，请重新发起登录"),
            OAuthErrorKind::Expired
        );
        assert_eq!(
            classify_oauth_error("GitHub authorization was denied"),
            OAuthErrorKind::Denied
        );
        assert_eq!(
            classify_oauth_error("OAuth 登录已取消，请重新发起登录"),
            OAuthErrorKind::Cancelled
        );
        assert_eq!(classify_oauth_error("network down"), OAuthErrorKind::Other);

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
            let denied = oauth_error_text(
                lang,
                OAuthErrorKind::Denied,
                &gpui::SharedString::from("raw"),
            );
            assert_ne!(denied.as_ref(), "raw");
            let custom = oauth_error_text(
                lang,
                OAuthErrorKind::Other,
                &gpui::SharedString::from("raw err"),
            );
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
        assert_eq!(
            pop.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            vec!["a", "b", "c"]
        );

        // Newest sorts descending by published_at
        let newest = build_market_view(1, true, &items, &my_packs, &liked, "");
        assert_eq!(
            newest.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            vec!["b", "c", "a"]
        );

        // Liked filters locally across catalog + my_packs
        let favs = build_market_view(2, true, &items, &my_packs, &liked, "");
        assert_eq!(
            favs.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            vec!["c", "mine-1"]
        );
        assert!(build_market_view(2, false, &items, &my_packs, &liked, "").is_empty());

        // My published uses prefetched my_packs locally
        let own = build_market_view(3, true, &items, &my_packs, &liked, "");
        assert_eq!(
            own.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            vec!["mine-1"]
        );

        // Local search filters any tab immediately
        let searched = build_market_view(1, true, &items, &my_packs, &liked, "mid");
        assert_eq!(
            searched.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            vec!["c"]
        );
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
        let cached = market
            .detail
            .as_ref()
            .expect("cached preview opens immediately");
        assert_eq!(cached.prompt, "Loaded full prompt");
    }
}
