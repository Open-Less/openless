use super::*;
use openless_core::app_catalog::ClientIdentifiers;
use openless_core::app_style_routing::AppStyleAssignment as Assignment;
use std::collections::{BTreeMap, HashMap};

const NARROW_WIDTH_DP: f32 = 860.;
const PICKER_WIDTH_DP: f32 = 220.;
const CANDIDATE_PREVIEW_LIMIT: usize = 50;
const ROW_HEIGHT_DP: f32 = 56.;
const MEMBER_ROW_STRIDE_DP: f32 = 44.;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum RouteTarget {
    App(String),
    Category(String),
}

impl RouteTarget {
    fn assignment(&self, style_pack_id: Option<String>) -> Assignment {
        match self {
            Self::App(app_id) => Assignment::App {
                app_id: app_id.clone(),
                style_pack_id,
            },
            Self::Category(category) => Assignment::Category {
                category: category.clone(),
                style_pack_id,
            },
        }
    }

    fn current<'a>(&self, routes: &'a AppStyleRouting) -> Option<&'a String> {
        match self {
            Self::App(id) => routes
                .apps
                .iter()
                .find(|e| e.app.id == *id)?
                .style_pack_id
                .as_ref(),
            Self::Category(id) => routes.categories.get(id),
        }
    }

    fn key(&self) -> SharedString {
        match self {
            Self::App(id) => format!("route-app-{id}").into(),
            Self::Category(id) => format!("route-category-{id}").into(),
        }
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RouteScope {
    #[default]
    All,
    Apps,
    Categories,
}

fn is_narrow_layout(stacked_pref: bool, width: f32) -> bool {
    stacked_pref || width < NARROW_WIDTH_DP
}

fn mode_icon(mode: PolishMode) -> &'static str {
    match mode {
        PolishMode::Raw => "mic",
        PolishMode::Light => "feather",
        PolishMode::Structured => "layout",
        PolishMode::Formal => "doc",
    }
}

fn resolve_default_pack<'a>(styles: &'a [StylePack], active_id: &str) -> Option<&'a StylePack> {
    styles
        .iter()
        .find(|pack| pack.id == active_id && pack.enabled)
        .or_else(|| styles.iter().find(|pack| pack.active && pack.enabled))
}

fn visible_mapped_counts(scope: RouteScope, apps: usize, categories: usize) -> (usize, usize) {
    match scope {
        RouteScope::All => (apps, categories),
        RouteScope::Apps => (apps, 0),
        RouteScope::Categories => (0, categories),
    }
}

fn candidate_slice(total: usize, query_empty: bool, show_all: bool) -> (usize, usize) {
    if !query_empty || show_all || total <= CANDIDATE_PREVIEW_LIMIT {
        (total, 0)
    } else {
        (CANDIDATE_PREVIEW_LIMIT, total - CANDIDATE_PREVIEW_LIMIT)
    }
}

fn is_matchable_client(ids: &ClientIdentifiers, canonical_client_id: Option<&str>) -> bool {
    let matchable = if cfg!(target_os = "macos") {
        !ids.macos_bundle_ids.is_empty()
            || (!ids.macos_bundle_prefixes.is_empty() && !ids.installed_web_app_names.is_empty())
    } else if cfg!(windows) {
        !ids.windows_executable_stems.is_empty()
    } else {
        !ids.linux_program_names.is_empty() || !ids.linux_desktop_ids.is_empty()
    };
    matchable && canonical_client_id.is_none()
}

struct CachedMember {
    id: String,
    name: String,
    name_lower: String,
    category: Option<String>,
}

#[derive(Default)]
pub(super) struct RouteCache {
    data_key: (u64, &'static str, usize, usize, usize, usize),
    members: Vec<CachedMember>,
    category_counts: HashMap<String, usize>,
    category_labels: HashMap<String, SharedString>,
    category_search_lower: Vec<String>,
    app_search_lower: Vec<String>,
    mapped_apps: Vec<usize>,
    mapped_categories: Vec<usize>,
    unmapped_apps: Vec<usize>,
    unmapped_categories: Vec<usize>,
    apps_query: String,
    search_apps: Vec<usize>,
    search_categories: Vec<usize>,
    member_key: (Option<String>, String),
    filtered_members: Vec<usize>,
}

impl RouteCache {
    fn sync(
        &mut self,
        revision: u64,
        lang: &'static str,
        r: &AppStyleRouting,
        apps_needle: &str,
        member_cat: Option<&str>,
        member_query: &str,
    ) {
        let data_key = (
            revision,
            lang,
            r.catalog.clients.len(),
            r.catalog.categories.len(),
            r.apps.len(),
            r.memberships.len(),
        );
        let rebuilt = self.data_key != data_key;
        if rebuilt {
            self.data_key = data_key;
            let mut map: BTreeMap<String, (String, Option<String>)> = BTreeMap::new();
            for app in &r.catalog.clients {
                if !is_matchable_client(&app.identifiers, app.canonical_client_id.as_deref()) {
                    continue;
                }
                let id = format!("catalog:{}", app.id);
                let category = r
                    .memberships
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| Some(app.category.clone()));
                map.insert(id, (app.name.clone(), category));
            }
            for app in &r.apps {
                map.insert(
                    app.member_id.clone(),
                    (app.app.name.clone(), app.category.clone()),
                );
            }
            self.category_counts.clear();
            self.members.clear();
            self.members.reserve(map.len());
            for (id, (name, category)) in map {
                if let Some(cat) = &category {
                    *self.category_counts.entry(cat.clone()).or_insert(0) += 1;
                }
                let name_lower = name.to_lowercase();
                self.members.push(CachedMember {
                    id,
                    name,
                    name_lower,
                    category,
                });
            }

            self.category_labels.clear();
            self.category_search_lower.clear();
            self.category_search_lower
                .reserve(r.catalog.categories.len());
            self.mapped_categories.clear();
            self.unmapped_categories.clear();
            for (i, category) in r.catalog.categories.iter().enumerate() {
                let localized = category
                    .details
                    .get("labels")
                    .and_then(|labels| labels[lang].as_str())
                    .unwrap_or(&category.name);
                self.category_labels
                    .insert(category.id.clone(), localized.to_owned().into());
                self.category_search_lower.push(format!(
                    "{}\n{}\n{}",
                    localized.to_lowercase(),
                    category.name.to_lowercase(),
                    category.id.to_lowercase()
                ));
                if r.categories.contains_key(&category.id) {
                    self.mapped_categories.push(i);
                } else {
                    self.unmapped_categories.push(i);
                }
            }

            self.app_search_lower.clear();
            self.app_search_lower.reserve(r.apps.len());
            self.mapped_apps.clear();
            self.unmapped_apps.clear();
            for (i, entry) in r.apps.iter().enumerate() {
                let cat_term = entry
                    .category
                    .as_deref()
                    .and_then(|id| self.category_labels.get(id))
                    .map(|s| s.to_lowercase())
                    .unwrap_or_default();
                self.app_search_lower.push(format!(
                    "{}\n{}",
                    entry.app.name.to_lowercase(),
                    cat_term
                ));
                if entry.style_pack_id.is_some() {
                    self.mapped_apps.push(i);
                } else {
                    self.unmapped_apps.push(i);
                }
            }
        }

        if rebuilt || self.apps_query != apps_needle {
            self.apps_query.clear();
            self.apps_query.push_str(apps_needle);
            self.search_apps.clear();
            self.search_categories.clear();
            if !apps_needle.is_empty() {
                for (i, hay) in self.app_search_lower.iter().enumerate() {
                    if hay.contains(apps_needle) {
                        self.search_apps.push(i);
                    }
                }
                for (i, hay) in self.category_search_lower.iter().enumerate() {
                    if hay.contains(apps_needle) {
                        self.search_categories.push(i);
                    }
                }
            }
        }

        let want_member_key = (member_cat.map(str::to_owned), member_query.to_owned());
        if rebuilt || self.member_key != want_member_key {
            self.member_key = want_member_key;
            self.filtered_members.clear();
            if let Some(cat) = member_cat {
                for (i, m) in self.members.iter().enumerate() {
                    if member_query.is_empty() || m.name_lower.contains(member_query) {
                        self.filtered_members.push(i);
                    }
                }
                self.filtered_members.sort_by(|&a, &b| {
                    let ma = &self.members[a];
                    let mb = &self.members[b];
                    (ma.category.as_deref() != Some(cat), ma.name_lower.as_str())
                        .cmp(&(mb.category.as_deref() != Some(cat), mb.name_lower.as_str()))
                });
            }
        }
    }

    fn category_label(&self, id: &str) -> SharedString {
        self.category_labels
            .get(id)
            .cloned()
            .unwrap_or_else(|| SharedString::from(id.to_owned()))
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

    fn show_routes(&mut self, mut routing: AppStyleRouting, cx: &mut Context<Self>) {
        routing
            .apps
            .sort_by_cached_key(|entry| entry.app.name.to_lowercase());
        let apps = routing
            .apps
            .iter()
            .map(|e| e.app.clone())
            .collect::<Vec<_>>();
        self.packs.routing = Some(routing);
        self.packs.route_revision = self.packs.route_revision.wrapping_add(1);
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

    fn finish_route_removal(&mut self, target: &RouteTarget, cx: &mut Context<Self>) {
        if !self
            .packs
            .route_removal
            .as_ref()
            .is_some_and(|(pending, _)| pending == target)
        {
            return;
        }
        if let Some((_, routes)) = self.packs.route_removal.take() {
            self.packs.route_busy = false;
            self.show_routes(routes, cx);
            if let Some(network) = self.packs.route_pending.take() {
                self.routing(network, cx);
            }
            cx.notify();
        }
    }

    fn remove_route(&mut self, target: RouteTarget, expected: &str, cx: &mut Context<Self>) {
        if self.packs.route_busy
            || self
                .packs
                .routing
                .as_ref()
                .and_then(|routes| target.current(routes))
                .map(String::as_str)
                != Some(expected)
        {
            return;
        }
        self.packs.route_busy = true;
        self.packs.route_revision = self.packs.route_revision.wrapping_add(1);
        let core = self.desktop.core.clone();
        let clear = target.assignment(None);
        self.work(
            cx,
            async move { Ok(core.set_app_style_assignment(clear)?) },
            move |s, result, cx| {
                match result {
                    Ok(routes) => {
                        s.packs.route_removal = Some((target.clone(), routes));
                        s.toast(s.t("common.deleted"), false, cx);
                        // A scope or page change can unmount the source row mid-collapse.
                        let duration =
                            crate::motion::config().scale_ms(crate::motion::DURATION_MD_EXIT_MS);
                        cx.spawn(async move |view, cx| {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(duration as u64 + 80))
                                .await;
                            let _ = view.update(cx, |s, cx| s.finish_route_removal(&target, cx));
                        })
                        .detach();
                    }
                    Err(error) => {
                        s.packs.route_busy = false;
                        s.toast(error.to_string(), true, cx);
                        if let Some(network) = s.packs.route_pending.take() {
                            s.routing(network, cx);
                        }
                    }
                }
            },
        );
        cx.notify();
    }

    fn mapped_row(&self, target: RouteTarget, body: Div, cx: &Context<Self>) -> ListDeleteCollapse {
        let deleting = self
            .packs
            .route_removal
            .as_ref()
            .is_some_and(|(pending, _)| pending == &target);
        let weak = cx.weak_entity();
        ListDeleteCollapse::new(target.key(), deleting, body, move |_, cx| {
            let _ = weak.update(cx, |s, cx| s.finish_route_removal(&target, cx));
        })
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
        for pack in &self.styles {
            if pack.enabled {
                choices.push((self.style_label(pack), current == Some(&pack.id)));
                ids.push(Some(pack.id.clone()));
            }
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
                ElementId::NamedChild(Box::new(id), target.key()),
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
        for pack in &self.styles {
            if pack.enabled {
                let selected = active_pack.is_some_and(|cur| cur.id == pack.id);
                choices.push((self.style_label(pack), selected));
                ids.push(pack.id.clone());
            }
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

    fn rule_row_shell(&self, narrow: bool, is_last: bool, leading: Div, picker: AnyElement) -> Div {
        let p = self.p;
        let base = if narrow {
            col()
                .w_full()
                .py(dp(10.))
                .gap(dp(8.))
                .child(leading)
                .child(div().w_full().min_w_0().child(picker))
        } else {
            row()
                .w_full()
                .h(dp(ROW_HEIGHT_DP))
                .gap(dp(12.))
                .justify_between()
                .child(leading)
                .child(div().w(dp(PICKER_WIDTH_DP)).flex_shrink_0().child(picker))
        };
        base.when(!is_last, |d| d.border_b_1().border_color(p.hairline()))
    }

    #[allow(clippy::too_many_arguments)]
    fn render_app_row(
        &self,
        r: &AppStyleRouting,
        entry_idx: usize,
        slot: &'static str,
        use_current: &SharedString,
        show_configured_badge: bool,
        narrow: bool,
        is_last: bool,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let p = self.p;
        let entry = r.apps.get(entry_idx)?;
        let app = &entry.app;
        let inherited = entry
            .category
            .as_ref()
            .and_then(|key| r.categories.get(key))
            .and_then(|id| self.styles.iter().find(|st| st.id == *id && st.enabled))
            .map_or_else(
                || use_current.clone(),
                |pack| {
                    self.lang.fmt(
                        "appStyles.inherit",
                        &[("pack", self.style_label(pack).to_string())],
                    )
                },
            );
        let subtitle = entry
            .category
            .as_deref()
            .map(|c| self.packs.route_cache.category_label(c))
            .unwrap_or_else(|| self.t("appStyles.byApp"));
        let icon_tile = row()
            .size(dp(32.))
            .flex_shrink_0()
            .rounded(radius::sm())
            .bg(p.bg)
            .justify_center()
            .when_else(
                self.packs.apps.contains_key(&app.id),
                |d| d.child(img(self.packs.apps[&app.id].clone()).size(dp(20.))),
                |d| d.child(icon("layout", 16., p.muted)),
            );
        let title_row = row()
            .w_full()
            .min_w_0()
            .gap(dp(6.))
            .child(
                p.truncated(app.name.clone(), 13.5, FontWeight::MEDIUM, p.ink)
                    .flex_1(),
            )
            .when(
                show_configured_badge && entry.style_pack_id.is_some(),
                |d| {
                    d.child(
                        p.badge(self.t("appStyles.configuredBadge"))
                            .text_color(p.blue)
                            .bg(p.subtle)
                            .py(dp(2.)),
                    )
                },
            );
        let leading = row()
            .flex_1()
            .min_w_0()
            .gap(dp(10.))
            .child(icon_tile)
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(dp(2.))
                    .child(title_row)
                    .child(p.truncated(subtitle, 12., FontWeight::NORMAL, p.muted)),
            );
        let a11y_name = self
            .lang
            .fmt("appStyles.selectFor", &[("name", app.name.clone())]);
        let key = app.id.clone();
        let picker = self.assignment_picker(
            (slot, entry_idx).into(),
            a11y_name,
            entry.style_pack_id.as_ref(),
            RouteTarget::App(key),
            inherited,
            cx,
        );
        Some(self.rule_row_shell(narrow, is_last, leading, picker))
    }

    #[allow(clippy::too_many_arguments)]
    fn render_category_row(
        &self,
        r: &AppStyleRouting,
        cat_idx: usize,
        member_btn_slot: &'static str,
        picker_slot: &'static str,
        use_current: &SharedString,
        show_configured_badge: bool,
        narrow: bool,
        is_last: bool,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let p = self.p;
        let category = r.catalog.categories.get(cat_idx)?;
        let id = category.id.clone();
        let open_id = id.clone();
        let count = self
            .packs
            .route_cache
            .category_counts
            .get(&id)
            .copied()
            .unwrap_or(0);
        let title = self.packs.route_cache.category_label(&id);
        let title_str = title.to_string();
        let assigned = r.categories.get(&category.id);
        let choose_label = self.t("appStyles.chooseApps");
        let icon_tile = row()
            .size(dp(32.))
            .flex_shrink_0()
            .rounded(radius::sm())
            .bg(p.bg)
            .justify_center()
            .child(icon(category_icon_name(&id), 16., p.secondary));
        let title_row = row()
            .w_full()
            .min_w_0()
            .gap(dp(6.))
            .child(
                p.truncated(title.clone(), 13.5, FontWeight::MEDIUM, p.ink)
                    .flex_1(),
            )
            .when(show_configured_badge && assigned.is_some(), |d| {
                d.child(
                    p.badge(self.t("appStyles.configuredBadge"))
                        .text_color(p.blue)
                        .bg(p.subtle)
                        .py(dp(2.)),
                )
            });
        let manage_btn: Stateful<Div> = if narrow {
            p.tool(
                (member_btn_slot, cat_idx),
                "chevRight",
                choose_label.clone(),
            )
            .size(dp(28.))
        } else {
            p.control((member_btn_slot, cat_idx))
                .named(
                    self.lang
                        .fmt("appStyles.appsFor", &[("name", title_str.clone())]),
                )
                .h(dp(28.))
                .px(dp(10.))
                .text_size(dp(12.))
                .text_color(p.secondary)
                .child(choose_label)
        }
        .on_press(self.click(cx, move |s, _, cx| {
            s.packs.member_scroll.scroll_to_item(0, ScrollStrategy::Top);
            s.packs.member = Some(open_id.clone());
            cx.notify();
        }));
        let leading = row()
            .flex_1()
            .min_w_0()
            .gap(dp(10.))
            .child(icon_tile)
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(dp(2.))
                    .child(title_row)
                    .child(p.tabular(p.truncated(
                        self.lang.count("appStyles.selectedApps", count),
                        12.,
                        FontWeight::NORMAL,
                        p.muted,
                    ))),
            )
            .child(manage_btn);
        let a11y_name = self.lang.fmt("appStyles.selectFor", &[("name", title_str)]);
        let key = category.id.clone();
        let picker = self.assignment_picker(
            (picker_slot, cat_idx).into(),
            a11y_name,
            assigned,
            RouteTarget::Category(key),
            use_current.clone(),
            cx,
        );
        Some(self.rule_row_shell(narrow, is_last, leading, picker))
    }

    fn member_editor_card(
        &self,
        category: String,
        member_search: Div,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.p;
        let category_title = self.packs.route_cache.category_label(&category);
        let count = self
            .packs
            .route_cache
            .category_counts
            .get(&category)
            .copied()
            .unwrap_or(0);
        let members_count = self.packs.route_cache.filtered_members.len();
        let mut card = p
            .card()
            .flex_1()
            .min_h_0()
            .gap(dp(12.))
            .overflow_hidden()
            .child(
                row()
                    .w_full()
                    .gap(dp(8.))
                    .flex_shrink_0()
                    .child(
                        p.control("back-member")
                            .named(self.t("appStyles.backToRules"))
                            .h(dp(32.))
                            .px(dp(8.))
                            .gap(dp(4.))
                            .child(icon("chevLeft", 14., p.text))
                            .child(self.t("modal.back"))
                            .on_press(self.click(cx, |s, _, cx| {
                                s.packs.member = None;
                                s.reset_input("members");
                                cx.notify();
                            })),
                    )
                    .child(
                        p.truncated(category_title, 15., FontWeight::SEMIBOLD, p.ink)
                            .flex_1(),
                    )
                    .child(
                        p.numeric(
                            self.lang.count("appStyles.selectedApps", count),
                            12.,
                            p.secondary,
                        )
                        .min_w(dp(56.))
                        .justify_end()
                        .flex_shrink_0(),
                    ),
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
            card = card.child(empty_row);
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
                            let member = s.packs.route_cache.members.get(m_idx)?;
                            let checked = member.category.as_deref() == Some(category.as_str());
                            let assignment = Assignment::Membership {
                                member_id: member.id.clone(),
                                category: (!checked).then(|| category.clone()),
                            };
                            let prev_category = member.category.clone();
                            let member_id = member.id.clone();
                            let app_name = member.name.clone();
                            let target_name = target_label.to_string();
                            let other_category = (!checked)
                                .then_some(member.category.as_deref())
                                .flatten()
                                .map(|v| s.packs.route_cache.category_label(v));
                            let apply = move |s: &mut Workspace, cx: &mut Context<Workspace>| {
                                let revert_category = prev_category.clone();
                                let member_id = member_id.clone();
                                let app_name = app_name.clone();
                                let target_name = target_name.clone();
                                s.assign_with(
                                    Some(assignment.clone()),
                                    move |s, cx| {
                                        if !checked && revert_category.is_some() {
                                            let revert = Assignment::Membership {
                                                member_id,
                                                category: revert_category,
                                            };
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
            card = card.child(
                OverlayScroll::uniform("member-scroll", p, list, self.packs.member_scroll.clone())
                    .surface(p.card)
                    .flex_1(),
            );
        }
        card
    }

    pub fn routing_page(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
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
        let needle = raw_query.trim().to_lowercase();
        let member_query = if self.packs.member.is_some() {
            self.input_value("members", cx).trim().to_lowercase()
        } else {
            String::new()
        };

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
        if self.packs.route_cache.member_key.1 != member_query {
            self.packs
                .member_scroll
                .scroll_to_item(0, ScrollStrategy::Top);
        }
        if self.packs.routing.is_none() {
            if self.packs.route_busy {
                let add_rows = crate::skeleton::fill_rows(
                    (self.size.height - 460.).max(168.),
                    ROW_HEIGHT_DP,
                    3,
                    8,
                );
                return page
                    .child(
                        p.card().flex_shrink_0().h(dp(64.)).justify_center().child(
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
                        ),
                    )
                    .child(
                        p.card()
                            .flex_shrink_0()
                            .gap(dp(10.))
                            .child(
                                label(self.t("appStyles.configuredRules"), 14., p.ink)
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(crate::skeleton::list_rows_sized(
                                "routing-mapped-skel",
                                p,
                                4,
                                ROW_HEIGHT_DP,
                                0.,
                                false,
                            )),
                    )
                    .child(
                        p.card()
                            .flex_1()
                            .min_h_0()
                            .gap(dp(12.))
                            .overflow_hidden()
                            .child(
                                label(self.t("appStyles.searchAndAdd"), 14., p.ink)
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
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
                                "routing-add-skel",
                                p,
                                add_rows,
                                ROW_HEIGHT_DP,
                                0.,
                                false,
                            )),
                    );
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

        // Tier 1: 当前默认 (pinned so precedence baseline is always anchored)
        if self.packs.member.is_none() || !narrow {
            page = page.child(self.default_style_bar(narrow, cx));
        }

        {
            let r = self.packs.routing.as_ref().unwrap();
            self.packs.route_cache.sync(
                self.packs.route_revision,
                self.lang.code,
                r,
                &needle,
                self.packs.member.as_deref(),
                &member_query,
            );
        }

        if let Some(category) = self.packs.member.clone() {
            return page.child(self.member_editor_card(category, member_search, w, cx));
        }

        let r = self.packs.routing.as_ref().unwrap();
        let use_current = self.t("appStyles.useCurrent");
        let scope = self.packs.route_scope;

        let route_notice = self.packs.route_error.then(|| {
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
                div()
                    .px(dp(4.))
                    .child(paragraph(self.t("appStyles.cachedCatalog"), 12.5, p.muted))
            }
        });

        // Tier 2: 已有映射 (apps first, then categories — matches actual precedence)
        let mapped_apps = &self.packs.route_cache.mapped_apps;
        let mapped_cats = &self.packs.route_cache.mapped_categories;
        let (vis_apps, vis_cats) =
            visible_mapped_counts(scope, mapped_apps.len(), mapped_cats.len());
        let total_mapped = mapped_apps.len() + mapped_cats.len();
        let shown_mapped = vis_apps + vis_cats;

        let segments = p.segments();
        let scope_control = segments.track().children(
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
        );
        let mapped_title = row()
            .gap(dp(8.))
            .child(
                label(self.t("appStyles.configuredRules"), 14., p.ink)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                p.numeric(total_mapped.to_string(), 12., p.secondary)
                    .min_w(dp(30.))
                    .justify_center()
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(p.bg)
                    .px(dp(8.))
                    .py(dp(1.)),
            );
        let mapped_header = if narrow {
            col()
                .w_full()
                .gap(dp(10.))
                .child(mapped_title)
                .child(scope_control)
        } else {
            row()
                .w_full()
                .justify_between()
                .gap(dp(12.))
                .child(mapped_title)
                .child(scope_control)
        };

        let mut mapped_card = p
            .card()
            .flex_shrink_0()
            .child(div().pb(dp(6.)).child(mapped_header));
        if shown_mapped == 0 {
            mapped_card = mapped_card.child(self.empty_state(
                "routing-mapped-empty",
                EmptySize::Row,
                EmptyKind::FirstUse,
                self.t("appStyles.configuredEmpty"),
            ));
        } else {
            let mut idx = 0usize;
            if vis_apps > 0 {
                for &app_i in mapped_apps {
                    idx += 1;
                    if let Some(el) = self.render_app_row(
                        r,
                        app_i,
                        "application",
                        &use_current,
                        false,
                        narrow,
                        idx == shown_mapped,
                        cx,
                    ) {
                        mapped_card = mapped_card.child(self.mapped_row(
                            RouteTarget::App(r.apps[app_i].app.id.clone()),
                            el,
                            cx,
                        ));
                    }
                }
            }
            if vis_cats > 0 {
                for &cat_i in mapped_cats {
                    idx += 1;
                    if let Some(el) = self.render_category_row(
                        r,
                        cat_i,
                        "category-members",
                        "category",
                        &use_current,
                        false,
                        narrow,
                        idx == shown_mapped,
                        cx,
                    ) {
                        mapped_card = mapped_card.child(self.mapped_row(
                            RouteTarget::Category(r.catalog.categories[cat_i].id.clone()),
                            el,
                            cx,
                        ));
                    }
                }
            }
        }

        // Tier 3: 搜索添加 (search box stays pinned above results — zero layout shift)
        let query_empty = needle.is_empty();
        let cand_apps = if query_empty {
            &self.packs.route_cache.unmapped_apps
        } else {
            &self.packs.route_cache.search_apps
        };
        let cand_cats = if query_empty {
            &self.packs.route_cache.unmapped_categories
        } else {
            &self.packs.route_cache.search_categories
        };
        let total_candidates = cand_apps.len() + cand_cats.len();
        let (shown_apps_count, hidden_apps_count) =
            candidate_slice(cand_apps.len(), query_empty, self.packs.route_show_all);
        let shown_candidates = shown_apps_count + cand_cats.len();

        let mut add_card = p
            .card()
            .flex_shrink_0()
            .gap(dp(10.))
            .child(
                row()
                    .w_full()
                    .gap(dp(8.))
                    .child(
                        label(self.t("appStyles.searchAndAdd"), 14., p.ink)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .when(total_candidates > 0 || !query_empty, |d| {
                        d.child(
                            p.numeric(total_candidates.to_string(), 12., p.secondary)
                                .rounded_full()
                                .bg(p.bg)
                                .px(dp(8.))
                                .py(dp(1.)),
                        )
                    }),
            )
            .child(search);

        if total_candidates == 0 {
            if !query_empty {
                let trimmed = raw_query.trim().to_owned();
                add_card = add_card.child(
                    self.empty_state(
                        "routing-apps-no-results",
                        EmptySize::Card,
                        EmptyKind::NoResults,
                        self.lang
                            .fmt("emptyStates.noResults.appsTitle", &[("query", trimmed)]),
                    )
                    .description(self.t("emptyStates.noResults.appsDesc"))
                    .primary(EmptyAction::new(
                        "clear-app-search",
                        self.t("emptyStates.clearSearch"),
                        self.click(cx, |s, w, cx| {
                            s.reset_input("search");
                            s.focus_input("search", w, cx);
                            cx.notify();
                        }),
                    )),
                );
            } else if r.apps.is_empty() {
                add_card = add_card.child(
                    self.empty_state(
                        "routing-apps-first-use",
                        EmptySize::Card,
                        EmptyKind::FirstUse,
                        self.t("emptyStates.firstUse.appRoutingTitle"),
                    )
                    .description(self.t("appStyles.empty"))
                    .icon("app-window"),
                );
            }
        } else {
            let mut list_box = col().w_full();
            let mut idx = 0usize;
            for &app_i in cand_apps.iter().take(shown_apps_count) {
                idx += 1;
                if let Some(el) = self.render_app_row(
                    r,
                    app_i,
                    "search-application",
                    &use_current,
                    !query_empty,
                    narrow,
                    idx == shown_candidates && hidden_apps_count == 0,
                    cx,
                ) {
                    list_box = list_box.child(el);
                }
            }
            if hidden_apps_count > 0 {
                let expand_label = self.lang.fmt(
                    "appStyles.showMoreApps",
                    &[("count", hidden_apps_count.to_string())],
                );
                list_box = list_box.child(
                    row()
                        .w_full()
                        .justify_center()
                        .py(dp(8.))
                        .when(!cand_cats.is_empty(), |d| {
                            d.border_b_1().border_color(p.hairline())
                        })
                        .child(
                            p.control("show-more-candidates")
                                .named(expand_label.clone())
                                .h(dp(30.))
                                .px(dp(12.))
                                .text_color(p.blue)
                                .child(expand_label)
                                .on_press(self.click(cx, |s, _, cx| {
                                    s.packs.route_show_all = true;
                                    cx.notify();
                                })),
                        ),
                );
            }
            for &cat_i in cand_cats {
                idx += 1;
                if let Some(el) = self.render_category_row(
                    r,
                    cat_i,
                    "search-category-members",
                    "search-category",
                    &use_current,
                    !query_empty,
                    narrow,
                    idx == shown_candidates,
                    cx,
                ) {
                    list_box = list_box.child(el);
                }
            }
            add_card = add_card.child(list_box);
        }

        let scroll_body = col()
            .gap(dp(16.))
            .pr(dp(2.))
            .child(crate::motion::Disclosure {
                id: "routing-error-slot".into(),
                body: route_notice,
            })
            .child(mapped_card)
            .child(add_card);

        page.child(OverlayScroll::new("routing-scroll", p, scroll_body).flex_1())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AppStyleRouting, BTreeMap, CANDIDATE_PREVIEW_LIMIT, ClientIdentifiers, RouteCache,
        RouteScope, StylePack, candidate_slice, is_narrow_layout, resolve_default_pack,
        visible_mapped_counts,
    };
    use openless_core::app_catalog::{AppCatalog, CatalogCategory, CatalogClient};
    use openless_core::app_style_routing::{AppStyleEntry, InputApp};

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
                        name: "Apple Notes Very Long Application Name".into(),
                    },
                    category: Some("writing".into()),
                    seen: true,
                    style_pack_id: None,
                },
            ],
        }
    }

    #[test]
    fn route_delete_is_scoped_to_one_application_or_one_category() {
        use super::{Assignment, RouteTarget};
        let mut routing = sample_routing();
        let app = RouteTarget::App(routing.apps[0].app.id.clone());
        let category = RouteTarget::Category("coding".into());
        assert_eq!(app.current(&routing).unwrap(), "builtin.formal");
        assert_eq!(category.current(&routing).unwrap(), "builtin.intent");
        assert_ne!(RouteTarget::App("coding".into()).key(), category.key());
        let Assignment::App {
            app_id,
            style_pack_id,
        } = app.assignment(None)
        else {
            panic!("clearing an application must preserve the category");
        };
        assert_eq!(app_id, routing.apps[0].app.id);
        assert!(style_pack_id.is_none());
        routing.apps[0].style_pack_id = style_pack_id;
        assert!(app.current(&routing).is_none());
        assert_eq!(category.current(&routing).unwrap(), "builtin.intent");
        assert!(
            matches!(category.assignment(None), Assignment::Category { category, style_pack_id: None } if category == "coding")
        );
    }

    #[test]
    fn splits_mapped_and_unmapped_without_redundancy_when_query_is_empty() {
        let routing = sample_routing();
        let mut cache = RouteCache::default();
        cache.sync(1, "zh-CN", &routing, "", None, "");
        assert_eq!(cache.mapped_apps, vec![0]);
        assert_eq!(cache.unmapped_apps, vec![1]);
        assert_eq!(cache.mapped_categories, vec![0]);
        assert_eq!(cache.unmapped_categories, vec![1]);
        assert!(cache.search_apps.is_empty());
        assert!(cache.search_categories.is_empty());
        assert_eq!(cache.category_label("coding").as_ref(), "编程开发");
        assert_eq!(cache.category_label("unknown").as_ref(), "unknown");
    }

    #[test]
    fn search_matches_mapped_unmapped_and_localized_categories() {
        let routing = sample_routing();
        let mut cache = RouteCache::default();
        cache.sync(1, "zh-CN", &routing, "编程", None, "");
        assert_eq!(cache.search_apps, vec![0]);
        assert_eq!(cache.search_categories, vec![0]);

        cache.sync(1, "en", &routing, "notes", None, "");
        assert_eq!(cache.search_apps, vec![1]);
        assert!(cache.search_categories.is_empty());
        assert_eq!(cache.category_label("writing").as_ref(), "Writing");

        cache.sync(1, "en", &routing, "nonexistent", None, "");
        assert!(cache.search_apps.is_empty());
        assert!(cache.search_categories.is_empty());
    }

    #[test]
    fn member_filter_orders_checked_apps_first_and_respects_query() {
        let routing = sample_routing();
        let mut cache = RouteCache::default();
        cache.sync(1, "en", &routing, "", Some("writing"), "");
        assert_eq!(cache.filtered_members.len(), 2);
        let first = &cache.members[cache.filtered_members[0]];
        assert_eq!(first.category.as_deref(), Some("writing"));

        cache.sync(1, "en", &routing, "", Some("writing"), "studio");
        assert_eq!(cache.filtered_members.len(), 1);
        assert_eq!(
            cache.members[cache.filtered_members[0]].name,
            "Visual Studio Code"
        );
    }

    #[test]
    fn layout_scope_and_candidate_helpers_cover_narrow_and_large_lists() {
        assert!(is_narrow_layout(true, 1280.));
        assert!(is_narrow_layout(false, 780.));
        assert!(!is_narrow_layout(false, 980.));
        assert_eq!(visible_mapped_counts(RouteScope::All, 2, 3), (2, 3));
        assert_eq!(visible_mapped_counts(RouteScope::Apps, 2, 3), (2, 0));
        assert_eq!(visible_mapped_counts(RouteScope::Categories, 2, 3), (0, 3));
        assert_eq!(
            candidate_slice(80, true, false),
            (CANDIDATE_PREVIEW_LIMIT, 30)
        );
        assert_eq!(candidate_slice(80, true, true), (80, 0));
        assert_eq!(candidate_slice(80, false, false), (80, 0));
    }

    #[test]
    fn resolve_default_pack_prefers_matching_enabled_id_and_handles_missing() {
        let base = openless_core::builtin_intent_pack();
        let a = StylePack {
            id: "a".into(),
            enabled: true,
            active: false,
            ..base.clone()
        };
        let b = StylePack {
            id: "b".into(),
            enabled: true,
            active: true,
            ..base.clone()
        };
        let disabled = StylePack {
            id: "c".into(),
            enabled: false,
            active: false,
            ..base
        };
        let styles = vec![a, b, disabled];
        assert_eq!(
            resolve_default_pack(&styles, "a").map(|p| p.id.as_str()),
            Some("a")
        );
        assert_eq!(
            resolve_default_pack(&styles, "c").map(|p| p.id.as_str()),
            Some("b")
        );
        assert_eq!(
            resolve_default_pack(&styles, "missing").map(|p| p.id.as_str()),
            Some("b")
        );
        assert!(resolve_default_pack(&[], "missing").is_none());
    }

    #[test]
    fn category_icons_are_distinct_for_all_six_groups() {
        let icons: std::collections::HashSet<_> =
            ["coding", "chat", "email", "writing", "office", "browser"]
                .into_iter()
                .map(super::category_icon_name)
                .collect();
        assert_eq!(icons.len(), 6);
        assert!(!icons.contains("folder"));
        assert_eq!(super::category_icon_name("unknown"), "folder");
    }
}
