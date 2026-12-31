use super::*;
pub(super) use openless_core::app_style_routing::query::RouteTarget;
use openless_core::app_style_routing::{
    AppStyleAssignment as Assignment,
    query::{RoutingIndex, enabled_packs, resolve_default_pack},
};
use std::collections::HashSet;

const NARROW_WIDTH_DP: f32 = 860.;
const SPLIT_WIDTH_DP: f32 = 980.;
const PICKER_WIDTH_DP: f32 = 220.;
const ROUTING_LIST_WIDTH_DP: f32 = 320.;
const DETAIL_PICKER_WIDTH_DP: f32 = 320.;
const ROW_HEIGHT_DP: f32 = 52.;
const MEMBER_ROW_STRIDE_DP: f32 = 44.;

fn route_key(target: &RouteTarget) -> SharedString {
    match target {
        RouteTarget::App(id) => format!("route-app-{id}").into(),
        RouteTarget::Category(id) => format!("route-category-{id}").into(),
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RouteScope {
    #[default]
    All,
    Apps,
    Categories,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum RouteEntry {
    App(usize),
    Category(usize),
}

#[derive(Default)]
struct RouteList {
    mapped: Vec<RouteEntry>,
    other: Vec<RouteEntry>,
}

impl RouteList {
    fn total(&self) -> usize {
        self.mapped.len() + self.other.len()
    }

    fn entries(&self) -> impl Iterator<Item = RouteEntry> + '_ {
        self.mapped.iter().chain(self.other.iter()).copied()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RouteLayout {
    Split,
    List,
    Detail,
}

fn is_narrow_layout(stacked_pref: bool, width: f32) -> bool {
    stacked_pref || width < NARROW_WIDTH_DP
}

fn route_layout(
    stacked_pref: bool,
    width: f32,
    detail_open: bool,
    has_selection: bool,
) -> RouteLayout {
    if !is_narrow_layout(stacked_pref, width) && width >= SPLIT_WIDTH_DP {
        RouteLayout::Split
    } else if detail_open && has_selection {
        RouteLayout::Detail
    } else {
        RouteLayout::List
    }
}

fn mode_icon(mode: PolishMode) -> &'static str {
    match mode {
        PolishMode::Raw => "mic",
        PolishMode::Light => "feather",
        PolishMode::Structured => "layout",
        PolishMode::Formal => "doc",
    }
}

fn route_entry_target(routes: &AppStyleRouting, entry: RouteEntry) -> Option<RouteTarget> {
    match entry {
        RouteEntry::App(i) => routes
            .apps
            .get(i)
            .map(|entry| RouteTarget::App(entry.app.id.clone())),
        RouteEntry::Category(i) => routes
            .catalog
            .categories
            .get(i)
            .map(|category| RouteTarget::Category(category.id.clone())),
    }
}

fn route_target_exists(routes: &AppStyleRouting, target: &RouteTarget) -> bool {
    match target {
        RouteTarget::App(id) => routes.apps.iter().any(|entry| &entry.app.id == id),
        RouteTarget::Category(id) => routes
            .catalog
            .categories
            .iter()
            .any(|category| &category.id == id),
    }
}

fn push_route_entry(
    list: &mut RouteList,
    seen: &mut HashSet<(bool, String)>,
    routes: &AppStyleRouting,
    entry: RouteEntry,
    mapped: bool,
) {
    let key = match route_entry_target(routes, entry) {
        Some(RouteTarget::App(id)) => (false, id),
        Some(RouteTarget::Category(id)) => (true, id),
        None => return,
    };
    if !seen.insert(key) {
        return;
    }
    if mapped {
        list.mapped.push(entry);
    } else {
        list.other.push(entry);
    }
}

fn route_list(
    index: &RoutingIndex,
    routes: &AppStyleRouting,
    query: &str,
    scope: RouteScope,
) -> RouteList {
    let mut list = RouteList::default();
    let mut seen = HashSet::new();
    let apps = matches!(scope, RouteScope::All | RouteScope::Apps);
    let categories = matches!(scope, RouteScope::All | RouteScope::Categories);
    let query = query.trim();
    if query.is_empty() {
        if apps {
            for &i in &index.mapped_apps {
                push_route_entry(&mut list, &mut seen, routes, RouteEntry::App(i), true);
            }
            for &i in &index.unmapped_apps {
                push_route_entry(&mut list, &mut seen, routes, RouteEntry::App(i), false);
            }
        }
        if categories {
            for &i in &index.mapped_categories {
                push_route_entry(&mut list, &mut seen, routes, RouteEntry::Category(i), true);
            }
            for &i in &index.unmapped_categories {
                push_route_entry(&mut list, &mut seen, routes, RouteEntry::Category(i), false);
            }
        }
    } else {
        let matches = index.search(query);
        if apps {
            for &i in &matches.apps {
                let mapped = routes
                    .apps
                    .get(i)
                    .is_some_and(|entry| entry.style_pack_id.is_some());
                push_route_entry(&mut list, &mut seen, routes, RouteEntry::App(i), mapped);
            }
        }
        if categories {
            for &i in &matches.categories {
                let mapped = routes
                    .catalog
                    .categories
                    .get(i)
                    .is_some_and(|category| routes.categories.contains_key(&category.id));
                push_route_entry(
                    &mut list,
                    &mut seen,
                    routes,
                    RouteEntry::Category(i),
                    mapped,
                );
            }
        }
    }
    list
}

fn reconcile_route_selection(
    selected: Option<RouteTarget>,
    index: &RoutingIndex,
    routes: &AppStyleRouting,
    scope: RouteScope,
) -> Option<RouteTarget> {
    if selected
        .as_ref()
        .is_some_and(|target| route_target_exists(routes, target))
    {
        return selected;
    }
    let list = route_list(index, routes, "", scope);
    list.entries()
        .find_map(|entry| route_entry_target(routes, entry))
}

#[derive(Default)]
pub(super) struct RouteCache {
    data_key: (u64, &'static str, usize, usize, usize, usize),
    index: RoutingIndex,
    list_key: Option<(String, RouteScope)>,
    list: RouteList,
    member_key: (Option<String>, String),
    filtered_members: Vec<usize>,
}

impl RouteCache {
    fn ensure_index(&mut self, revision: u64, lang: &'static str, routes: &AppStyleRouting) {
        let key = (
            revision,
            lang,
            routes.catalog.clients.len(),
            routes.catalog.categories.len(),
            routes.apps.len(),
            routes.memberships.len(),
        );
        if self.data_key != key {
            self.index = RoutingIndex::new(routes, lang, crate::DESKTOP);
            self.data_key = key;
            self.list_key = None;
            self.member_key = (None, String::new());
            self.filtered_members.clear();
        }
    }

    fn sync(
        &mut self,
        routes: &AppStyleRouting,
        query: &str,
        scope: RouteScope,
        category: Option<&str>,
        member_query: &str,
    ) {
        let list_changed = self
            .list_key
            .as_ref()
            .is_none_or(|(cached_query, cached_scope)| {
                cached_query != query || *cached_scope != scope
            });
        if list_changed {
            self.list = route_list(&self.index, routes, query, scope);
            self.list_key = Some((query.to_owned(), scope));
        }
        if self.member_key.0.as_deref() != category || self.member_key.1 != member_query {
            self.member_key = (category.map(str::to_owned), member_query.to_owned());
            self.filtered_members = category
                .map(|cat| self.index.members_for(cat, member_query))
                .unwrap_or_default();
        }
    }

    fn category_label(&self, id: &str) -> SharedString {
        self.index.category_label(id).to_owned().into()
    }
}

fn category_icon_name(category_id: &str) -> &'static str {
    match category_id {
        "coding" => "keyboard",
        "chat" => "message",
        "email" => "mail",
        "writing" => "feather",
        "office" => "doc",
        "browser" => "globe",
        _ => "folder",
    }
}

impl Workspace {
    pub(crate) fn routing_on_focus(&mut self, cx: &mut Context<Self>) {
        let local_cooldown = if self.packs.route_initial_error.is_some() {
            15
        } else {
            2
        };
        if self
            .packs
            .route_local_at
            .is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(local_cooldown))
        {
            return;
        }
        let net_cooldown = if self.packs.route_error { 15 } else { 60 };
        let network = self.packs.routing.is_none()
            || self
                .packs
                .route_net_at
                .is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(net_cooldown));
        self.routing(network, cx);
    }

    pub fn routing(&mut self, network: bool, cx: &mut Context<Self>) {
        if self.packs.route_busy {
            self.packs.route_pending = Some(self.packs.route_pending.unwrap_or(false) || network);
            return;
        }
        self.packs.route_busy = true;
        self.packs.route_local_at = Some(std::time::Instant::now());
        self.packs.route_revision += 1;
        let revision = self.packs.route_revision;
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move { Ok(core.app_style_routing()?) },
            move |s, result, cx| {
                if revision != s.packs.route_revision {
                    return;
                }
                s.packs.route_busy = false;
                match result {
                    Ok(routing) => {
                        s.packs.route_initial_error = None;
                        s.show_routes(routing, cx);
                    }
                    Err(e) => {
                        let raw = e.to_string();
                        if s.packs.routing.is_some() {
                            s.toast(raw, true, cx);
                        } else {
                            s.packs.route_initial_error = Some(raw.into());
                        }
                    }
                }
                if let Some(pending_net) = s.packs.route_pending.take() {
                    s.routing(network || pending_net, cx);
                    return;
                }
                if network {
                    let net_revision = s.packs.route_revision;
                    s.packs.route_net_at = Some(std::time::Instant::now());
                    let core = s.desktop.core.clone();
                    s.work(
                        cx,
                        async move { Ok(core.refresh_app_style_catalog().await?) },
                        move |s, result, cx| {
                            if s.packs.route_revision != net_revision {
                                return;
                            }
                            s.packs.route_error = result.is_err();
                            if let Ok(routing) = result {
                                s.packs.route_initial_error = None;
                                s.show_routes(routing, cx);
                            }
                        },
                    );
                }
            },
        );
    }

    fn reconcile_routes(&mut self) {
        let scope = self.packs.route_scope;
        let next = {
            let Some(routes) = self.packs.routing.as_ref() else {
                return;
            };
            self.packs
                .route_cache
                .ensure_index(self.packs.route_revision, self.lang.code, routes);
            reconcile_route_selection(
                self.packs.route_selected.clone(),
                &self.packs.route_cache.index,
                routes,
                scope,
            )
        };
        if next != self.packs.route_selected {
            let same_category = matches!(
                (&self.packs.route_selected, &next),
                (Some(RouteTarget::Category(a)), Some(RouteTarget::Category(b))) if a == b
            );
            if !same_category {
                self.reset_input("members");
                self.packs
                    .member_scroll
                    .scroll_to_item(0, ScrollStrategy::Top);
            }
            self.packs.route_selected = next;
            if self.packs.route_selected.is_none() {
                self.packs.route_detail_open = false;
            }
        }
    }

    fn select_route(&mut self, target: RouteTarget, open_detail: bool, cx: &mut Context<Self>) {
        if self.packs.route_selected.as_ref() != Some(&target) {
            self.reset_input("members");
            self.packs
                .member_scroll
                .scroll_to_item(0, ScrollStrategy::Top);
        }
        self.packs.route_selected = Some(target);
        if open_detail {
            self.packs.route_detail_open = true;
        }
        cx.notify();
    }

    fn back_to_route_list(&mut self, cx: &mut Context<Self>) {
        self.packs.route_detail_open = false;
        self.reset_input("members");
        cx.notify();
    }

    pub(crate) fn seed_routes_for_selftest(&mut self, routing: AppStyleRouting, cx: &mut Context<Self>) {
        self.show_routes(routing, cx);
    }

    fn show_routes(&mut self, mut routing: AppStyleRouting, cx: &mut Context<Self>) {
        routing.order_by_name();
        let apps = routing
            .apps
            .iter()
            .map(|e| e.app.clone())
            .collect::<Vec<_>>();
        self.packs.routing = Some(routing);
        self.packs.route_revision = self.packs.route_revision.wrapping_add(1);
        self.reconcile_routes();
        let host = self.desktop.platform.clone();
        let revision = self.packs.route_revision;
        self.work(
            cx,
            async move { Ok(host.app_icons(apps).await) },
            move |s, icons, _| {
                if revision != s.packs.route_revision {
                    return;
                }
                if let Ok(rows) = icons {
                    s.packs.apps = rows
                        .into_iter()
                        .filter_map(|(key, value)| Some((key, png_data(&value)?)))
                        .collect();
                }
            },
        );
    }

    fn assign(&mut self, assignment: Option<Assignment>, cx: &mut Context<Self>) {
        self.assign_with(assignment, |_, _| {}, cx);
    }

    fn assign_with(
        &mut self,
        assignment: Option<Assignment>,
        on_success: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.packs.route_busy {
            return;
        }
        self.packs.route_busy = true;
        self.packs.route_revision += 1;
        let revision = self.packs.route_revision;
        let core = self.desktop.core.clone();
        let mut on_success = Some(on_success);
        self.work(
            cx,
            async move {
                Ok(match assignment {
                    Some(value) => core.set_app_style_assignment(value)?,
                    None => core.clear_input_app_history()?,
                })
            },
            move |s, result, cx| {
                if revision != s.packs.route_revision {
                    return;
                }
                s.packs.route_busy = false;
                match result {
                    Ok(routing) => {
                        s.show_routes(routing, cx);
                        if let Some(cb) = on_success.take() {
                            cb(s, cx);
                        }
                    }
                    Err(error) => s.toast(error.to_string(), true, cx),
                }
                if let Some(pending_net) = s.packs.route_pending.take() {
                    s.routing(pending_net, cx);
                }
            },
        );
    }

    fn remove_route(&mut self, target: RouteTarget, expected: &str, cx: &mut Context<Self>) {
        if self.packs.route_busy {
            return;
        }
        let Some(clear) = self
            .packs
            .routing
            .as_ref()
            .and_then(|routes| target.clear_if_current(routes, expected))
        else {
            return;
        };
        self.packs.route_busy = true;
        self.packs.route_revision = self.packs.route_revision.wrapping_add(1);
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move { Ok(core.set_app_style_assignment(clear)?) },
            move |s, result, cx| match result {
                Ok(routes) => {
                    s.packs.route_busy = false;
                    s.toast(s.t("common.deleted"), false, cx);
                    s.show_routes(routes, cx);
                    if let Some(network) = s.packs.route_pending.take() {
                        s.routing(network, cx);
                    }
                    cx.notify();
                }
                Err(error) => {
                    s.packs.route_busy = false;
                    s.toast(error.to_string(), true, cx);
                    if let Some(network) = s.packs.route_pending.take() {
                        s.routing(network, cx);
                    }
                }
            },
        );
        cx.notify();
    }

    fn assignment_picker(
        &self,
        id: ElementId,
        accessible_name: SharedString,
        current: Option<&String>,
        target: RouteTarget,
        inherit: SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut choices = Vec::with_capacity(self.styles.len() + 1);
        let mut ids = Vec::with_capacity(self.styles.len() + 1);
        if current.is_none() {
            choices.push((inherit.clone(), true));
            ids.push(None);
        }
        for pack in enabled_packs(&self.styles) {
            choices.push((self.style_label(pack), current == Some(&pack.id)));
            ids.push(Some(pack.id.clone()));
        }
        let label = choices
            .iter()
            .find(|(_, yes)| *yes)
            .map_or_else(|| self.t("appStyles.missingPack"), |(name, _)| name.clone());
        let update = target.clone();
        let picker = self.picker_select(
            id.clone(),
            accessible_name.clone(),
            label.clone(),
            true,
            Some(self.p.bg),
            choices,
            cx,
            move |s, i, _, cx| {
                if let Some(Some(pack)) = ids.get(i) {
                    s.assign(Some(update.assignment(Some(pack.clone()))), cx);
                }
            },
        );
        let Some(expected) = current.cloned() else {
            return picker;
        };
        let verb = self.t("common.delete");
        let trigger = self.p.tool(
            ElementId::NamedChild(Box::new(id.clone()), "remove".into()),
            "trash",
            verb.clone(),
        );
        let delete = if self.packs.route_busy {
            trigger.opacity(0.42).cursor_default().into_any_element()
        } else {
            Popconfirm::new(
                ElementId::NamedChild(Box::new(id), route_key(&target)),
                self.p,
                trigger,
                format!("{verb} · {accessible_name}\n{label} → {inherit}"),
                verb,
                self.t("common.cancel"),
                self.click(cx, move |s, _, cx| {
                    s.remove_route(target.clone(), &expected, cx)
                }),
            )
            .into_any_element()
        };
        row()
            .w_full()
            .gap(dp(4.))
            .child(div().flex_1().min_w_0().child(picker))
            .child(delete)
            .into_any_element()
    }

    fn default_style_bar(&self, narrow: bool, cx: &Context<Self>) -> Div {
        let p = self.p;
        let active_pack = resolve_default_pack(&self.styles, &self.prefs.active_style_pack_id);
        let pack_icon = active_pack.and_then(|pack| self.packs.icons.get(&pack.id).cloned());
        let icon_glyph = active_pack.map_or("style", |pack| mode_icon(pack.base_mode));
        let mut choices = Vec::with_capacity(self.styles.len());
        let mut ids = Vec::with_capacity(self.styles.len());
        for pack in enabled_packs(&self.styles) {
            let selected = active_pack.is_some_and(|cur| cur.id == pack.id);
            choices.push((self.style_label(pack), selected));
            ids.push(pack.id.clone());
        }
        let trigger_label = active_pack
            .map(|pack| self.style_label(pack))
            .unwrap_or_else(|| self.t("appStyles.missingPack"));
        let bar_title = self.t("appStyles.currentDefault");
        let picker = self.picker_select(
            ("default-style-picker", 0usize).into(),
            bar_title.clone(),
            trigger_label,
            true,
            Some(p.bg),
            choices,
            cx,
            move |s, i, _, cx| {
                if let Some(id) = ids.get(i) {
                    s.activate_dictation_style(id.clone(), cx);
                }
            },
        );
        let tile = {
            let base = row()
                .size(dp(32.))
                .flex_shrink_0()
                .rounded(radius::sm())
                .bg(p.bg)
                .justify_center();
            match pack_icon {
                Some(image) => base.child(img(image).size(dp(18.))),
                None => base.child(icon(icon_glyph, 16., p.ink)),
            }
        };
        let meta = col()
            .flex_1()
            .min_w_0()
            .gap(dp(2.))
            .child(p.truncated(bar_title, 13.5, FontWeight::SEMIBOLD, p.ink))
            .child(p.truncated(
                self.t("appStyles.currentDefaultHint"),
                12.,
                FontWeight::NORMAL,
                p.muted,
            ));
        let picker_slot = if narrow {
            div().w_full().min_w_0().child(picker)
        } else {
            div().w(dp(PICKER_WIDTH_DP)).flex_shrink_0().child(picker)
        };
        let card = p.card().flex_shrink_0();
        if narrow {
            card.gap(dp(10.))
                .child(row().w_full().gap(dp(12.)).child(tile).child(meta))
                .child(picker_slot)
        } else {
            card.child(
                row()
                    .w_full()
                    .gap(dp(12.))
                    .justify_between()
                    .child(
                        row()
                            .flex_1()
                            .min_w_0()
                            .gap(dp(12.))
                            .child(tile)
                            .child(meta),
                    )
                    .child(picker_slot),
            )
        }
    }

    fn route_scope_control(&self, cx: &Context<Self>) -> Div {
        let scope = self.packs.route_scope;
        let segments = self.p.segments();
        segments.track().children(
            [
                (RouteScope::All, "appStyles.scopeAll"),
                (RouteScope::Apps, "appStyles.byApp"),
                (RouteScope::Categories, "appStyles.byCategory"),
            ]
            .into_iter()
            .map(|(value, key)| {
                segments
                    .item(key, self.t(key), scope == value)
                    .on_press(self.click(cx, move |s, _, cx| {
                        s.packs.route_scope = value;
                        cx.notify();
                    }))
            }),
        )
    }

    fn route_section_header(&self, title: SharedString, count: usize) -> Div {
        let p = self.p;
        row()
            .w_full()
            .flex_shrink_0()
            .gap(dp(8.))
            .px(dp(8.))
            .pt(dp(10.))
            .pb(dp(4.))
            .child(label(title, 12., p.secondary).font_weight(FontWeight::SEMIBOLD))
            .child(
                p.numeric(count.to_string(), 11., p.muted)
                    .rounded_full()
                    .bg(p.bg)
                    .px(dp(7.))
                    .py(dp(1.)),
            )
    }

    fn route_row(
        &self,
        routes: &AppStyleRouting,
        entry: RouteEntry,
        selected: Option<&RouteTarget>,
        open_detail: bool,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let p = self.p;
        let (target, icon_tile, title, subtitle, style_label, explicit) = match entry {
            RouteEntry::App(i) => {
                let entry = routes.apps.get(i)?;
                let app = &entry.app;
                let icon_tile = match self.packs.apps.get(&app.id) {
                    Some(image) => row()
                        .size(dp(32.))
                        .flex_shrink_0()
                        .rounded(radius::sm())
                        .bg(p.bg)
                        .justify_center()
                        .child(img(image.clone()).size(dp(20.))),
                    None => row()
                        .size(dp(32.))
                        .flex_shrink_0()
                        .rounded(radius::sm())
                        .bg(p.bg)
                        .justify_center()
                        .child(icon("layout", 16., p.muted)),
                };
                let subtitle = entry
                    .category
                    .as_deref()
                    .map(|c| self.packs.route_cache.category_label(c))
                    .unwrap_or_else(|| self.t("appStyles.byApp"));
                let (style_label, explicit) = match entry.style_pack_id.as_deref() {
                    Some(id) => (
                        enabled_packs(&self.styles)
                            .find(|pack| pack.id == id)
                            .map_or_else(
                                || self.t("appStyles.missingPack"),
                                |pack| self.style_label(pack),
                            ),
                        true,
                    ),
                    None => {
                        let inherit = routes.inherited_pack(entry, &self.styles).map_or_else(
                            || self.t("appStyles.useCurrent"),
                            |pack| {
                                self.lang.fmt(
                                    "appStyles.inherit",
                                    &[("pack", self.style_label(pack).to_string())],
                                )
                            },
                        );
                        (inherit, false)
                    }
                };
                (
                    RouteTarget::App(app.id.clone()),
                    icon_tile,
                    SharedString::from(app.name.clone()),
                    subtitle,
                    style_label,
                    explicit,
                )
            }
            RouteEntry::Category(i) => {
                let category = routes.catalog.categories.get(i)?;
                let id = category.id.clone();
                let title = self.packs.route_cache.category_label(&id);
                let count = self
                    .packs
                    .route_cache
                    .index
                    .category_counts
                    .get(&id)
                    .copied()
                    .unwrap_or(0);
                let subtitle = self.lang.count("appStyles.selectedApps", count);
                let icon_tile = row()
                    .size(dp(32.))
                    .flex_shrink_0()
                    .rounded(radius::sm())
                    .bg(p.bg)
                    .justify_center()
                    .child(icon(category_icon_name(&id), 16., p.secondary));
                let (style_label, explicit) = match routes.categories.get(&id) {
                    Some(pack_id) => (
                        enabled_packs(&self.styles)
                            .find(|pack| &pack.id == pack_id)
                            .map_or_else(
                                || self.t("appStyles.missingPack"),
                                |pack| self.style_label(pack),
                            ),
                        true,
                    ),
                    None => (self.t("appStyles.useCurrent"), false),
                };
                (
                    RouteTarget::Category(id),
                    icon_tile,
                    title,
                    subtitle,
                    style_label,
                    explicit,
                )
            }
        };
        let is_selected = selected == Some(&target);
        let badge = p
            .badge(style_label.clone())
            .max_w(dp(104.))
            .truncate()
            .hover_if_truncated_inset(p, 11., FontWeight::MEDIUM, 0., style_label)
            .text_color(if explicit { p.blue } else { p.muted })
            .when(explicit, |d| d.bg(p.subtle));
        let click_target = target.clone();
        let a11y = self
            .lang
            .fmt("appStyles.selectFor", &[("name", title.to_string())]);
        let row_id: ElementId =
            SharedString::from(format!("routing-row-{}", route_key(&target))).into();
        Some(
            row()
                .id(row_id)
                .tab(a11y, is_selected)
                .w_full()
                .min_h(dp(ROW_HEIGHT_DP))
                .flex_shrink_0()
                .rounded(radius::md())
                .border_1()
                .border_color(if is_selected {
                    p.line_strong()
                } else {
                    transparent_black()
                })
                .px(dp(8.))
                .py(dp(7.))
                .gap(dp(10.))
                .cursor_pointer()
                .when(is_selected, |d| d.bg(p.active))
                .when(!is_selected, move |d| d.hover(move |s| s.bg(p.hover)))
                .active(move |s| s.bg(p.pressed_bg()))
                .child(icon_tile)
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(dp(1.))
                        .child(p.truncated(title, 13.5, FontWeight::MEDIUM, p.ink))
                        .child(p.truncated(subtitle, 11.5, FontWeight::NORMAL, p.muted)),
                )
                .child(badge)
                .on_press(self.click(cx, move |s, _, cx| {
                    s.select_route(click_target.clone(), open_detail, cx)
                })),
        )
    }

    fn route_list_body(
        &self,
        needle: &str,
        selected: Option<&RouteTarget>,
        open_detail: bool,
        cx: &Context<Self>,
    ) -> Div {
        let routes = self.packs.routing.as_ref().unwrap();
        let list = &self.packs.route_cache.list;
        let mut body = col().w_full().gap(dp(2.)).px(dp(2.)).py(dp(2.));
        if needle.is_empty() {
            if !list.mapped.is_empty() {
                body =
                    body.child(self.route_section_header(
                        self.t("appStyles.configuredRules"),
                        list.mapped.len(),
                    ));
                for &entry in &list.mapped {
                    if let Some(row) = self.route_row(routes, entry, selected, open_detail, cx) {
                        body = body.child(row);
                    }
                }
            }
            if !list.other.is_empty() {
                body = body.child(
                    self.route_section_header(self.t("appStyles.searchAndAdd"), list.other.len()),
                );
                for &entry in &list.other {
                    if let Some(row) = self.route_row(routes, entry, selected, open_detail, cx) {
                        body = body.child(row);
                    }
                }
            }
        } else {
            for entry in list.entries() {
                if let Some(row) = self.route_row(routes, entry, selected, open_detail, cx) {
                    body = body.child(row);
                }
            }
        }
        body
    }

    fn route_list_empty(&self, needle: &str, scope: RouteScope, cx: &Context<Self>) -> Div {
        let state = if !needle.is_empty() {
            self.empty_state(
                "routing-list-no-results",
                EmptySize::Card,
                EmptyKind::NoResults,
                self.lang.fmt(
                    "emptyStates.noResults.appsTitle",
                    &[("query", needle.to_owned())],
                ),
            )
            .description(self.t("emptyStates.noResults.appsDesc"))
            .primary(EmptyAction::new(
                "clear-route-search",
                self.t("emptyStates.clearSearch"),
                self.click(cx, |s, w, cx| {
                    s.reset_input("search");
                    s.focus_input("search", w, cx);
                    cx.notify();
                }),
            ))
        } else {
            let routes = self.packs.routing.as_ref();
            let no_apps = scope == RouteScope::Apps && routes.is_some_and(|r| r.apps.is_empty())
                || routes.is_some_and(|r| r.apps.is_empty() && r.catalog.categories.is_empty());
            let (title, desc, glyph) = if no_apps {
                (
                    self.t("emptyStates.firstUse.appRoutingTitle"),
                    self.t("appStyles.empty"),
                    "app-window",
                )
            } else {
                (
                    self.t("appStyles.configuredEmpty"),
                    SharedString::default(),
                    "folder",
                )
            };
            let mut empty = self
                .empty_state(
                    "routing-list-empty",
                    EmptySize::Card,
                    EmptyKind::FirstUse,
                    title,
                )
                .icon(glyph);
            if !desc.is_empty() {
                empty = empty.description(desc);
            }
            empty
        };
        col()
            .w_full()
            .flex_1()
            .min_h_0()
            .justify_center()
            .child(state)
    }

    fn route_list_content(
        &self,
        needle: &str,
        selected: Option<&RouteTarget>,
        open_detail: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        if self.packs.route_cache.list.total() == 0 {
            self.route_list_empty(needle, self.packs.route_scope, cx)
                .into_any_element()
        } else {
            OverlayScroll::new(
                "routing-list",
                self.p,
                self.route_list_body(needle, selected, open_detail, cx),
            )
            .flex_1()
            .into_any_element()
        }
    }

    fn route_detail_empty(&self) -> Div {
        let p = self.p;
        p.card()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .justify_center()
            .overflow_hidden()
            .child(
                self.empty_state(
                    "routing-detail-empty",
                    EmptySize::Card,
                    EmptyKind::FirstUse,
                    self.t("appStyles.configuredEmpty"),
                )
                .icon("app-window"),
            )
    }

    fn route_detail_header(
        &self,
        narrow: bool,
        icon_tile: Div,
        title: SharedString,
        subtitle: SharedString,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.p;
        let mut header = col().w_full().flex_shrink_0().gap(dp(12.));
        if narrow {
            let back_label = self.t("modal.back");
            header = header.child(
                row().w_full().flex_shrink_0().child(
                    p.control("back-route-detail")
                        .named(back_label.clone())
                        .h(dp(32.))
                        .px(dp(8.))
                        .gap(dp(4.))
                        .child(icon("chevLeft", 14., p.text))
                        .child(back_label)
                        .on_press(self.click(cx, |s, _, cx| s.back_to_route_list(cx))),
                ),
            );
        }
        header.child(
            row()
                .w_full()
                .min_w_0()
                .gap(dp(12.))
                .child(icon_tile)
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(dp(2.))
                        .child(p.truncated(title, 18., FontWeight::SEMIBOLD, p.ink))
                        .child(p.truncated(subtitle, 12.5, FontWeight::NORMAL, p.muted)),
                ),
        )
    }

    fn route_style_section(
        &self,
        target: RouteTarget,
        name: SharedString,
        current: Option<&String>,
        inherit: SharedString,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.p;
        let caption = self
            .lang
            .fmt("appStyles.selectFor", &[("name", name.to_string())]);
        let picker_id =
            ElementId::NamedChild(Box::new("routing-detail".into()), route_key(&target));
        let picker =
            self.assignment_picker(picker_id, caption.clone(), current, target, inherit, cx);
        col()
            .w_full()
            .flex_shrink_0()
            .gap(dp(8.))
            .child(label(caption, 12.5, p.secondary).font_weight(FontWeight::SEMIBOLD))
            .child(
                div()
                    .w_full()
                    .max_w(dp(DETAIL_PICKER_WIDTH_DP))
                    .child(picker),
            )
    }

    fn app_detail(&self, app_id: &str, narrow: bool, cx: &Context<Self>) -> Div {
        let p = self.p;
        let routes = self.packs.routing.as_ref().unwrap();
        let Some(entry) = routes.apps.iter().find(|entry| entry.app.id == app_id) else {
            return self.route_detail_empty();
        };
        let app = &entry.app;
        let title = SharedString::from(app.name.clone());
        let subtitle = entry
            .category
            .as_deref()
            .map(|category| self.packs.route_cache.category_label(category))
            .unwrap_or_else(|| self.t("appStyles.byApp"));
        let icon_tile = match self.packs.apps.get(&app.id) {
            Some(image) => row()
                .size(dp(40.))
                .flex_shrink_0()
                .rounded(radius::md())
                .bg(p.bg)
                .justify_center()
                .child(img(image.clone()).size(dp(24.))),
            None => row()
                .size(dp(40.))
                .flex_shrink_0()
                .rounded(radius::md())
                .bg(p.bg)
                .justify_center()
                .child(icon("layout", 20., p.muted)),
        };
        let use_current = self.t("appStyles.useCurrent");
        let inherit = routes.inherited_pack(entry, &self.styles).map_or_else(
            || use_current.clone(),
            |pack| {
                self.lang.fmt(
                    "appStyles.inherit",
                    &[("pack", self.style_label(pack).to_string())],
                )
            },
        );
        let style = self.route_style_section(
            RouteTarget::App(app.id.clone()),
            title.clone(),
            entry.style_pack_id.as_ref(),
            inherit,
            cx,
        );
        p.card()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .gap(dp(16.))
            .overflow_hidden()
            .child(self.route_detail_header(narrow, icon_tile, title, subtitle, cx))
            .child(style)
            .child(
                paragraph(self.t("appStyles.priority"), 12.5, p.muted)
                    .max_w(Palette::prose_max_w(12.5, 52.)),
            )
    }

    fn category_detail(
        &self,
        category: &str,
        narrow: bool,
        member_search: Div,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.p;
        let routes = self.packs.routing.as_ref().unwrap();
        let Some(found) = routes
            .catalog
            .categories
            .iter()
            .find(|item| item.id == category)
        else {
            return self.route_detail_empty();
        };
        let id = found.id.clone();
        let title = self.packs.route_cache.category_label(&id);
        let count = self
            .packs
            .route_cache
            .index
            .category_counts
            .get(&id)
            .copied()
            .unwrap_or(0);
        let subtitle = self.lang.count("appStyles.selectedApps", count);
        let icon_tile = row()
            .size(dp(40.))
            .flex_shrink_0()
            .rounded(radius::md())
            .bg(p.bg)
            .justify_center()
            .child(icon(category_icon_name(&id), 20., p.secondary));
        let style = self.route_style_section(
            RouteTarget::Category(id.clone()),
            title.clone(),
            routes.categories.get(&id),
            self.t("appStyles.useCurrent"),
            cx,
        );
        let header = self.route_detail_header(narrow, icon_tile, title, subtitle, cx);
        let members = self.member_panel(id, member_search, w, cx);
        p.card()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .gap(dp(14.))
            .overflow_hidden()
            .child(header)
            .child(style)
            .child(members)
    }

    fn member_panel(
        &self,
        category: String,
        member_search: Div,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.p;
        let members_count = self.packs.route_cache.filtered_members.len();
        let mut panel = col()
            .w_full()
            .flex_1()
            .min_h_0()
            .gap(dp(10.))
            .child(
                label(self.t("appStyles.chooseApps"), 12.5, p.secondary)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(member_search);

        if members_count == 0 {
            let raw_query = self.input_value("members", cx);
            let trimmed = raw_query.trim();
            let empty_row = if !trimmed.is_empty() {
                self.empty_state(
                    "routing-members-no-results",
                    EmptySize::Card,
                    EmptyKind::NoResults,
                    self.lang.fmt(
                        "emptyStates.noResults.appsTitle",
                        &[("query", trimmed.to_owned())],
                    ),
                )
                .primary(EmptyAction::new(
                    "clear-member-search",
                    self.t("emptyStates.clearSearch"),
                    self.click(cx, |s, w, cx| {
                        s.reset_input("members");
                        s.focus_input("members", w, cx);
                        cx.notify();
                    }),
                ))
            } else {
                self.empty_state(
                    "routing-members-empty",
                    EmptySize::Row,
                    EmptyKind::FirstUse,
                    self.t("emptyStates.firstUse.appCategoryEmptyTitle"),
                )
            };
            panel = panel.child(empty_row);
        } else {
            let list = uniform_list(
                "membership",
                members_count,
                cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                    let p = s.p;
                    if s.packs.routing.is_none() {
                        return Vec::new();
                    }
                    let target_label = s.packs.route_cache.category_label(&category);
                    range
                        .filter_map(|i| {
                            let m_idx = *s.packs.route_cache.filtered_members.get(i)?;
                            let member = s.packs.route_cache.index.members.get(m_idx)?;
                            let checked = member.category.as_deref() == Some(category.as_str());
                            let (assignment, revert) = member.toggle(&category);
                            let app_name = member.name.clone();
                            let target_name = target_label.to_string();
                            let other_category = (!checked)
                                .then_some(member.category.as_deref())
                                .flatten()
                                .map(|v| s.packs.route_cache.category_label(v));
                            let apply = move |s: &mut Workspace, cx: &mut Context<Workspace>| {
                                let revert = revert.clone();
                                let app_name = app_name.clone();
                                let target_name = target_name.clone();
                                s.assign_with(
                                    Some(assignment.clone()),
                                    move |s, cx| {
                                        if let Some(revert) = revert {
                                            let msg = s.lang.fmt(
                                                "desktop.appMoved",
                                                &[("app", app_name), ("target", target_name)],
                                            );
                                            s.toast_undo(
                                                msg,
                                                std::rc::Rc::new(move |s, _, cx| {
                                                    s.assign(Some(revert.clone()), cx);
                                                }),
                                                cx,
                                            );
                                        }
                                    },
                                    cx,
                                );
                            };
                            let row_action = apply.clone();
                            Some(
                                div().w_full().pb(dp(4.)).child(
                                    row()
                                        .id(("member", i))
                                        .h(dp(40.))
                                        .w_full()
                                        .rounded(radius::inner(radius::CARD, 16.))
                                        .cursor_pointer()
                                        .px(dp(12.))
                                        .gap(dp(10.))
                                        .hover(move |d| d.bg(p.surface))
                                        .active(move |d| d.bg(p.pressed_bg()))
                                        .child(
                                            p.truncated(
                                                member.name.clone(),
                                                13.5,
                                                FontWeight::NORMAL,
                                                p.ink,
                                            )
                                            .flex_1(),
                                        )
                                        .when_some(other_category, |d, name| {
                                            let max_w = if is_narrow_layout(
                                                s.prefs.stacked_row_layout,
                                                s.size.width,
                                            ) {
                                                112.
                                            } else {
                                                156.
                                            };
                                            d.child(
                                                p.badge(name.clone())
                                                    .max_w(dp(max_w))
                                                    .truncate()
                                                    .hover_if_truncated_inset(
                                                        p,
                                                        11.,
                                                        FontWeight::NORMAL,
                                                        16.,
                                                        name,
                                                    )
                                                    .text_color(p.muted),
                                            )
                                        })
                                        .child(s.switch_control(
                                            SharedString::from(format!(
                                                "member-toggle-{}",
                                                member.id
                                            )),
                                            member.name.clone().into(),
                                            checked,
                                            cx,
                                            move |s, _, _, cx| apply(s, cx),
                                        ))
                                        .on_click(s.click(cx, move |s, _, cx| row_action(s, cx))),
                                ),
                            )
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .with_item_height(dp(MEMBER_ROW_STRIDE_DP).to_pixels(w.rem_size()))
            .flex_1()
            .min_h_0();
            panel = panel.child(
                OverlayScroll::uniform("member-scroll", p, list, self.packs.member_scroll.clone())
                    .surface(p.card)
                    .flex_1(),
            );
        }
        panel
    }

    pub fn routing_page(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        self.routing_page_inner(w, cx, |panels| panels)
    }

    pub(crate) fn routing_split_for_selftest(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
        inspect: impl FnOnce(Div) -> Div,
    ) -> Div {
        self.routing_page_inner(w, cx, inspect)
    }

    fn routing_page_inner(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
        split_inspect: impl FnOnce(Div) -> Div,
    ) -> Div {
        if self.packs.routing.is_none()
            && !self.packs.route_busy
            && self.packs.route_initial_error.is_none()
        {
            let view = cx.weak_entity();
            w.defer(cx, move |_, cx| {
                let _ = view.update(cx, |s, cx| {
                    if s.page == crate::shell::Page::Rules
                        && s.packs.routing.is_none()
                        && !s.packs.route_busy
                        && s.packs.route_initial_error.is_none()
                    {
                        s.routing(true, cx);
                    }
                });
            });
        }
        let p = self.p;
        let narrow = is_narrow_layout(self.prefs.stacked_row_layout, self.size.width);
        let member_search = self.input_search("members", self.t("appStyles.searchApps"), w, cx);
        let search = self.input_search("search", self.t("appStyles.searchPlaceholder"), w, cx);
        let raw_query = self.input_value("search", cx);
        let needle = raw_query.trim().to_owned();

        let header = row()
            .gap(dp(8.))
            .items_start()
            .flex_shrink_0()
            .child(p.heading("", self.t("appStyles.title"), self.t("appStyles.priority")))
            .child(
                row().hover_group("routing-toolbar").flex_shrink_0().child(
                    p.tool_in(
                        "clear-apps",
                        "trash",
                        self.t("appStyles.clearHistory"),
                        "routing-toolbar",
                        Placement::Bottom,
                    )
                    .on_press(self.click(cx, |s, w, cx| {
                        let title = s.t("appStyles.clearHistory");
                        s.destructive(
                            title.clone(),
                            s.t("appStyles.clearConfirm"),
                            title,
                            w,
                            cx,
                            |s, _, cx| {
                                s.confirmed(cx);
                                s.assign(None, cx);
                            },
                        );
                    })),
                ),
            );

        let mut page = col().size_full().gap(dp(16.)).child(header);
        if self.packs.routing.is_none() {
            if self.packs.route_busy {
                let list_rows = crate::skeleton::fill_rows(
                    (self.size.height - 420.).max(140.),
                    ROW_HEIGHT_DP,
                    4,
                    12,
                );
                let bar_skeleton = p.card().flex_shrink_0().h(dp(64.)).justify_center().child(
                    row()
                        .w_full()
                        .justify_between()
                        .gap(dp(12.))
                        .child(
                            div()
                                .w(relative(0.36))
                                .h(dp(12.))
                                .rounded(dp(6.))
                                .bg(p.line.opacity(0.8)),
                        )
                        .child(
                            div()
                                .w(dp(if narrow { 120. } else { PICKER_WIDTH_DP }))
                                .h(dp(32.))
                                .rounded(radius::md())
                                .bg(p.bg)
                                .border_1()
                                .border_color(p.line.opacity(0.6)),
                        ),
                );
                if narrow {
                    let card = p
                        .card()
                        .flex_1()
                        .min_h_0()
                        .gap(dp(10.))
                        .overflow_hidden()
                        .child(
                            div()
                                .w_full()
                                .h(dp(36.))
                                .flex_shrink_0()
                                .rounded(radius::md())
                                .bg(p.bg)
                                .border_1()
                                .border_color(p.line.opacity(0.6)),
                        )
                        .child(crate::skeleton::list_rows_sized(
                            "routing-mobile-skel",
                            p,
                            list_rows,
                            ROW_HEIGHT_DP,
                            0.,
                            false,
                        ));
                    return page.child(bar_skeleton).child(card);
                }
                let left = p
                    .card()
                    .w(dp(ROUTING_LIST_WIDTH_DP))
                    .flex_shrink_0()
                    .min_h_0()
                    .gap(dp(10.))
                    .overflow_hidden()
                    .child(
                        div()
                            .w_full()
                            .h(dp(36.))
                            .flex_shrink_0()
                            .rounded(radius::md())
                            .bg(p.bg)
                            .border_1()
                            .border_color(p.line.opacity(0.6)),
                    )
                    .child(crate::skeleton::list_rows_sized(
                        "routing-list-skel",
                        p,
                        list_rows,
                        ROW_HEIGHT_DP,
                        0.,
                        false,
                    ));
                let right = p
                    .card()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .gap(dp(12.))
                    .overflow_hidden()
                    .child(
                        div()
                            .w(relative(0.45))
                            .h(dp(16.))
                            .rounded(dp(8.))
                            .bg(p.line.opacity(0.8)),
                    )
                    .child(
                        div()
                            .w(relative(0.72))
                            .h(dp(12.))
                            .rounded(dp(6.))
                            .bg(p.line.opacity(0.6)),
                    )
                    .child(
                        div()
                            .w_full()
                            .max_w(dp(DETAIL_PICKER_WIDTH_DP))
                            .h(dp(34.))
                            .rounded(radius::md())
                            .bg(p.bg)
                            .border_1()
                            .border_color(p.line.opacity(0.6)),
                    );
                let panels = div()
                    .flex()
                    .gap(dp(16.))
                    .flex_1()
                    .min_h_0()
                    .child(left)
                    .child(right);
                return page.child(bar_skeleton).child(panels);
            }
            return page.child(
                self.empty_failed(
                    "routing-initial-failed",
                    EmptySize::Page,
                    ErrorScope::AppRouting,
                    self.packs
                        .route_initial_error
                        .as_ref()
                        .map(|e| e.as_ref())
                        .unwrap_or(""),
                    self.packs.route_busy,
                    self.click(cx, |s, _, cx| s.routing(true, cx)),
                ),
            );
        }

        self.reconcile_routes();
        let layout = route_layout(
            self.prefs.stacked_row_layout,
            self.size.width,
            self.packs.route_detail_open,
            self.packs.route_selected.is_some(),
        );
        if layout == RouteLayout::Split && self.packs.route_detail_open {
            self.packs.route_detail_open = false;
        }

        let selected_category = match &self.packs.route_selected {
            Some(RouteTarget::Category(id)) => Some(id.clone()),
            _ => None,
        };
        let member_query = if selected_category.is_some() {
            self.input_value("members", cx).trim().to_lowercase()
        } else {
            String::new()
        };
        let scroll_members = self.packs.route_cache.member_key.1 != member_query;
        if scroll_members {
            self.packs
                .member_scroll
                .scroll_to_item(0, ScrollStrategy::Top);
        }
        {
            let r = self.packs.routing.as_ref().unwrap();
            self.packs.route_cache.sync(
                r,
                &needle,
                self.packs.route_scope,
                selected_category.as_deref(),
                &member_query,
            );
        }

        let route_notice = {
            let r = self.packs.routing.as_ref().unwrap();
            self.packs.route_error.then(|| {
                if r.catalog.categories.is_empty() {
                    div().child(
                        self.empty_state(
                            "routing-catalog-failed",
                            EmptySize::Card,
                            EmptyKind::Failed,
                            self.t("emptyStates.failed.appStyleCatalogTitle"),
                        )
                        .icon("wifi-off")
                        .primary(
                            EmptyAction::new(
                                "retry-catalog",
                                self.t("emptyStates.tryAgain"),
                                self.click(cx, |s, _, cx| s.routing(true, cx)),
                            )
                            .retry(self.packs.route_busy),
                        ),
                    )
                } else {
                    div().px(dp(4.)).child(paragraph(
                        self.t("appStyles.cachedCatalog"),
                        12.5,
                        p.muted,
                    ))
                }
            })
        };

        if layout != RouteLayout::Detail {
            page = page.child(self.default_style_bar(layout != RouteLayout::Split, cx));
        }
        if route_notice.is_some() {
            page = page.child(crate::motion::Disclosure {
                id: "routing-error-slot".into(),
                body: route_notice,
            });
        }

        let selected = self.packs.route_selected.clone();
        let scope_control = self.route_scope_control(cx);
        match layout {
            RouteLayout::Split => {
                let list = p
                    .card()
                    .w(dp(ROUTING_LIST_WIDTH_DP))
                    .flex_shrink_0()
                    .min_h_0()
                    .gap(dp(10.))
                    .overflow_hidden()
                    .child(search)
                    .child(scope_control)
                    .child(self.route_list_content(&needle, selected.as_ref(), false, cx));
                let detail = match &selected {
                    Some(RouteTarget::App(id)) => self.app_detail(id, false, cx),
                    Some(RouteTarget::Category(id)) => {
                        self.category_detail(id, false, member_search, w, cx)
                    }
                    None => self.route_detail_empty(),
                };
                page.child(split_inspect(
                    div()
                        .flex()
                        .gap(dp(16.))
                        .flex_1()
                        .min_h_0()
                        .child(list)
                        .child(detail),
                ))
            }
            RouteLayout::List => {
                let list = p
                    .card()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .gap(dp(12.))
                    .overflow_hidden()
                    .child(search)
                    .child(scope_control)
                    .child(self.route_list_content(&needle, selected.as_ref(), true, cx));
                page.child(list)
            }
            RouteLayout::Detail => {
                let detail = match &selected {
                    Some(RouteTarget::App(id)) => self.app_detail(id, true, cx),
                    Some(RouteTarget::Category(id)) => {
                        self.category_detail(id, true, member_search, w, cx)
                    }
                    None => self.route_detail_empty(),
                };
                page.child(detail)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        RouteEntry, RouteLayout, RouteScope, RouteTarget, is_narrow_layout,
        reconcile_route_selection, route_key, route_layout, route_list,
    };
    use openless_core::{
        app_catalog::{AppCatalog, CatalogCategory, CatalogClient, ClientIdentifiers},
        app_style_routing::{AppStyleEntry, AppStyleRouting, InputApp, query::RoutingIndex},
    };
    use std::collections::{BTreeMap, HashSet};

    fn sample_routing() -> AppStyleRouting {
        let mut coding_details = BTreeMap::new();
        coding_details.insert(
            "labels".into(),
            serde_json::json!({ "zh-CN": "编程开发", "en": "Coding" }),
        );
        let mut writing_details = BTreeMap::new();
        writing_details.insert(
            "labels".into(),
            serde_json::json!({ "zh-CN": "写作记录", "en": "Writing" }),
        );
        let catalog = AppCatalog {
            schema_version: 1,
            reviewed_at: "2026-01-01".into(),
            categories: vec![
                CatalogCategory {
                    id: "coding".into(),
                    name: "Coding".into(),
                    prompt_guidance: String::new(),
                    details: coding_details,
                },
                CatalogCategory {
                    id: "writing".into(),
                    name: "Writing".into(),
                    prompt_guidance: String::new(),
                    details: writing_details,
                },
            ],
            clients: vec![
                CatalogClient {
                    id: "vscode".into(),
                    name: "Visual Studio Code".into(),
                    role: "editor".into(),
                    category: "coding".into(),
                    platforms: vec!["macos".into(), "windows".into(), "linux".into()],
                    identifiers: ClientIdentifiers {
                        macos_bundle_ids: vec!["com.microsoft.VSCode".into()],
                        windows_executable_stems: vec!["code".into()],
                        linux_program_names: vec!["code".into()],
                        ..Default::default()
                    },
                    canonical_client_id: None,
                    prompt_guidance: String::new(),
                    details: BTreeMap::new(),
                },
                CatalogClient {
                    id: "notes".into(),
                    name: "Notes".into(),
                    role: "editor".into(),
                    category: "writing".into(),
                    platforms: vec!["macos".into(), "windows".into(), "linux".into()],
                    identifiers: ClientIdentifiers {
                        macos_bundle_ids: vec!["com.apple.Notes".into()],
                        windows_executable_stems: vec!["notes".into()],
                        linux_program_names: vec!["notes".into()],
                        ..Default::default()
                    },
                    canonical_client_id: None,
                    prompt_guidance: String::new(),
                    details: BTreeMap::new(),
                },
            ],
            details: BTreeMap::new(),
        };
        let mut categories = BTreeMap::new();
        categories.insert("coding".into(), "builtin.intent".into());
        AppStyleRouting {
            catalog,
            memberships: BTreeMap::new(),
            categories,
            apps: vec![
                AppStyleEntry {
                    member_id: "catalog:vscode".into(),
                    app: InputApp {
                        id: "macos:com.microsoft.VSCode".into(),
                        name: "Visual Studio Code".into(),
                    },
                    category: Some("coding".into()),
                    seen: true,
                    style_pack_id: Some("builtin.formal".into()),
                },
                AppStyleEntry {
                    member_id: "catalog:notes".into(),
                    app: InputApp {
                        id: "macos:com.apple.Notes".into(),
                        name: "Apple Notes".into(),
                    },
                    category: Some("writing".into()),
                    seen: true,
                    style_pack_id: None,
                },
            ],
        }
    }

    fn sample_index(routes: &AppStyleRouting) -> RoutingIndex {
        RoutingIndex::new(routes, "zh-CN", crate::DESKTOP)
    }

    fn entries(list: &super::RouteList) -> Vec<RouteEntry> {
        list.entries().collect()
    }

    #[test]
    fn app_and_category_with_the_same_id_have_different_keys() {
        assert_ne!(
            route_key(&RouteTarget::App("coding".into())),
            route_key(&RouteTarget::Category("coding".into())),
        );
    }

    #[test]
    fn route_layout_splits_only_when_wide_and_narrow_uses_list_or_detail() {
        assert!(is_narrow_layout(true, 1280.));
        assert!(is_narrow_layout(false, 780.));
        assert!(!is_narrow_layout(false, 980.));
        assert_eq!(route_layout(false, 1200., false, true), RouteLayout::Split);
        assert_eq!(route_layout(false, 980., false, true), RouteLayout::Split);
        assert_eq!(route_layout(false, 979., false, true), RouteLayout::List);
        assert_eq!(route_layout(false, 979., true, true), RouteLayout::Detail);
        assert_eq!(route_layout(false, 979., true, false), RouteLayout::List);
        assert_eq!(route_layout(false, 1200., true, true), RouteLayout::Split);
        assert_eq!(route_layout(false, 780., false, true), RouteLayout::List);
        assert_eq!(route_layout(false, 780., true, true), RouteLayout::Detail);
        assert_eq!(route_layout(true, 1200., false, true), RouteLayout::List);
        assert_eq!(route_layout(true, 1200., true, true), RouteLayout::Detail);
    }

    #[test]
    fn route_list_respects_scope_and_never_duplicates_items() {
        let routes = sample_routing();
        let index = sample_index(&routes);

        let all = route_list(&index, &routes, "", RouteScope::All);
        assert_eq!(
            entries(&all),
            vec![
                RouteEntry::App(0),
                RouteEntry::Category(0),
                RouteEntry::App(1),
                RouteEntry::Category(1),
            ]
        );
        let apps_only = route_list(&index, &routes, "", RouteScope::Apps);
        assert_eq!(
            entries(&apps_only),
            vec![RouteEntry::App(0), RouteEntry::App(1)]
        );
        let categories_only = route_list(&index, &routes, "", RouteScope::Categories);
        assert_eq!(
            entries(&categories_only),
            vec![RouteEntry::Category(0), RouteEntry::Category(1)]
        );

        for (query, scope) in [
            ("", RouteScope::All),
            ("", RouteScope::Apps),
            ("", RouteScope::Categories),
            ("编程", RouteScope::All),
            ("编程", RouteScope::Apps),
            ("编程", RouteScope::Categories),
            ("notes", RouteScope::All),
            ("nonexistent", RouteScope::All),
        ] {
            let list = route_list(&index, &routes, query, scope);
            let mut unique = HashSet::new();
            for entry in list.entries() {
                assert!(unique.insert(entry), "duplicate {entry:?} for {query:?}");
                match entry {
                    RouteEntry::App(_) => assert!(scope != RouteScope::Categories),
                    RouteEntry::Category(_) => assert!(scope != RouteScope::Apps),
                }
            }
        }

        let matched = route_list(&index, &routes, "编程", RouteScope::All);
        assert_eq!(
            entries(&matched),
            vec![RouteEntry::App(0), RouteEntry::Category(0)]
        );
        let matched_apps = route_list(&index, &routes, "编程", RouteScope::Apps);
        assert_eq!(entries(&matched_apps), vec![RouteEntry::App(0)]);
        let matched_categories = route_list(&index, &routes, "编程", RouteScope::Categories);
        assert_eq!(entries(&matched_categories), vec![RouteEntry::Category(0)]);
        let no_match = route_list(&index, &routes, "nonexistent", RouteScope::All);
        assert!(no_match.mapped.is_empty() && no_match.other.is_empty());
    }

    #[test]
    fn reconcile_keeps_existing_selection_and_falls_back_to_first_visible_item() {
        let routes = sample_routing();
        let index = sample_index(&routes);
        let vscode = RouteTarget::App("macos:com.microsoft.VSCode".into());
        let coding = RouteTarget::Category("coding".into());
        let missing = RouteTarget::App("macos:removed".into());

        assert_eq!(
            reconcile_route_selection(Some(vscode.clone()), &index, &routes, RouteScope::All),
            Some(vscode.clone())
        );
        assert_eq!(
            reconcile_route_selection(Some(coding.clone()), &index, &routes, RouteScope::Apps),
            Some(coding.clone())
        );
        assert_eq!(
            reconcile_route_selection(Some(missing.clone()), &index, &routes, RouteScope::All),
            Some(vscode.clone())
        );
        assert_eq!(
            reconcile_route_selection(
                Some(missing.clone()),
                &index,
                &routes,
                RouteScope::Categories
            ),
            Some(coding.clone())
        );
        assert_eq!(
            reconcile_route_selection(Some(missing.clone()), &index, &routes, RouteScope::Apps),
            Some(vscode)
        );

        let mut empty = sample_routing();
        empty.apps.clear();
        empty.catalog.categories.clear();
        empty.categories.clear();
        let empty_index = sample_index(&empty);
        assert_eq!(
            reconcile_route_selection(
                Some(RouteTarget::App("macos:gone".into())),
                &empty_index,
                &empty,
                RouteScope::All
            ),
            None
        );
    }

    #[test]
    fn category_icons_are_distinct_for_all_six_groups() {
        let icons: HashSet<_> = ["coding", "chat", "email", "writing", "office", "browser"]
            .into_iter()
            .map(super::category_icon_name)
            .collect();
        assert_eq!(icons.len(), 6);
        assert!(!icons.contains("folder"));
        assert_eq!(super::category_icon_name("unknown"), "folder");
    }
}
