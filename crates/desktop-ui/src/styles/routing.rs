use super::*;
use openless_core::app_style_routing::AppStyleAssignment as Assignment;
use std::collections::{BTreeMap, HashMap};

struct CachedMember {
    id: String,
    name: String,
    name_lower: String,
    category: Option<String>,
}

#[derive(Default)]
pub(super) struct RouteCache {
    data_key: (u64, &'static str, usize, usize, usize),
    members: Vec<CachedMember>,
    category_counts: HashMap<String, usize>,
    category_labels: HashMap<String, SharedString>,
    apps_lower: Vec<String>,
    apps_query: String,
    filtered_apps: Vec<usize>,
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
            r.apps.len(),
            r.memberships.len(),
        );
        let rebuilt = self.data_key != data_key;
        if rebuilt {
            self.data_key = data_key;
            let mut map: BTreeMap<String, (String, Option<String>)> = BTreeMap::new();
            for app in &r.catalog.clients {
                let ids = &app.identifiers;
                let matchable = if cfg!(target_os = "macos") {
                    !ids.macos_bundle_ids.is_empty()
                        || (!ids.macos_bundle_prefixes.is_empty()
                            && !ids.installed_web_app_names.is_empty())
                } else if cfg!(windows) {
                    !ids.windows_executable_stems.is_empty()
                } else {
                    !ids.linux_program_names.is_empty() || !ids.linux_desktop_ids.is_empty()
                };
                if !matchable || app.canonical_client_id.is_some() {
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
            for category in &r.catalog.categories {
                let label: SharedString = category
                    .details
                    .get("labels")
                    .and_then(|labels| labels[lang].as_str())
                    .unwrap_or(&category.name)
                    .to_owned()
                    .into();
                self.category_labels.insert(category.id.clone(), label);
            }
            self.apps_lower = r
                .apps
                .iter()
                .map(|entry| entry.app.name.to_lowercase())
                .collect();
        }
        if rebuilt || self.apps_query != apps_needle {
            self.apps_query.clear();
            self.apps_query.push_str(apps_needle);
            self.filtered_apps.clear();
            for (i, lower) in self.apps_lower.iter().enumerate() {
                if apps_needle.is_empty() || lower.contains(apps_needle) {
                    self.filtered_apps.push(i);
                }
            }
        }
        let want_member_key = (
            member_cat.map(str::to_owned),
            member_query.to_owned(),
        );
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

    fn assignment_picker(
        &self,
        index: usize,
        key: String,
        current: Option<&String>,
        category: bool,
        inherit: SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut choices = Vec::with_capacity(self.styles.len() + 1);
        let mut ids = Vec::with_capacity(self.styles.len() + 1);
        choices.push((inherit, current.is_none()));
        ids.push(None);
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
        self.picker(
            (if category { "category" } else { "application" }, index),
            label,
            choices,
            cx,
            move |s, i, _, cx| {
                let style_pack_id = ids[i].clone();
                let assignment = if category {
                    Assignment::Category {
                        category: key.clone(),
                        style_pack_id,
                    }
                } else {
                    Assignment::App {
                        app_id: key.clone(),
                        style_pack_id,
                    }
                };
                s.assign(Some(assignment), cx);
            },
        )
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
        let member_search = self.input_search("members", self.t("appStyles.searchApps"), w, cx);
        let search = self.input_search("search", self.t("appStyles.searchApps"), w, cx);
        let needle = self.input_value("search", cx).to_lowercase();
        let member_query = if self.packs.member.is_some() {
            self.input_value("members", cx).to_lowercase()
        } else {
            String::new()
        };
        let header = row()
            .gap(dp(8.))
            .child(p.heading("", self.t("appStyles.title"), self.t("appStyles.priority")))
            .child(
                row()
                    .hover_group("routing-toolbar")
                    .gap(dp(8.))
                    .child(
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
        let mut page = col().size_full().gap(dp(20.)).child(header);
        if self.packs.routing.is_none() {
            if self.packs.route_busy {
                let left_rows = crate::skeleton::fill_rows(
                    (self.size.height - 250.).max(264.),
                    66.,
                    4,
                    14,
                );
                let right_rows = crate::skeleton::fill_rows(
                    (self.size.height - 300.).max(240.),
                    60.,
                    4,
                    14,
                );
                return page.child(
                    row()
                        .flex_1()
                        .min_h_0()
                        .gap(dp(18.))
                        .child(
                            p.card()
                                .flex_1()
                                .min_h_0()
                                .gap(dp(14.))
                                .overflow_hidden()
                                .child(
                                    label(self.t("appStyles.byCategory"), 16., p.ink)
                                        .font_weight(FontWeight::SEMIBOLD),
                                )
                                .child(crate::skeleton::list_rows_sized(
                                    "routing-left-skel",
                                    p,
                                    left_rows,
                                    66.,
                                    0.,
                                    false,
                                )),
                        )
                        .child(
                            p.card()
                                .flex_1()
                                .min_h_0()
                                .gap(dp(14.))
                                .overflow_hidden()
                                .child(
                                    label(self.t("appStyles.specificApps"), 16., p.ink)
                                        .font_weight(FontWeight::SEMIBOLD),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .h(dp(36.))
                                        .flex_shrink_0()
                                        .rounded(radius::inner(radius::CARD, 16.))
                                        .bg(p.bg)
                                        .border_1()
                                        .border_color(p.line.opacity(0.6)),
                                )
                                .child(crate::skeleton::list_rows_sized(
                                    "routing-right-skel",
                                    p,
                                    right_rows,
                                    60.,
                                    0.,
                                    false,
                                )),
                        ),
                );
            }
            return page.child(self.empty_failed(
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
            ));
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
        let r = self.packs.routing.as_ref().unwrap();
        let mut left = p.card().flex_1().overflow_hidden().child(
            div().pb(dp(14.)).child(
                label(self.t("appStyles.byCategory"), 16., p.ink)
                    .font_weight(FontWeight::SEMIBOLD),
            ),
        );
        let route_notice = self.packs.route_error.then(|| {
            let inner = if r.catalog.categories.is_empty() {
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
                div().child(paragraph(
                    self.t("appStyles.cachedCatalog"),
                    12.5,
                    p.muted,
                ))
            };
            inner.pb(dp(14.))
        });
        left = left.child(crate::motion::Disclosure {
            id: "routing-error-slot".into(),
            body: route_notice,
        });
        if let Some(category) = self.packs.member.clone() {
            let category_title = self.packs.route_cache.category_label(&category);
            let members_count = self.packs.route_cache.filtered_members.len();
            left = left
                .child(
                    row()
                        .gap(dp(8.))
                        .child(
                            p.tool("back-member", "chevLeft", self.t("common.close"))
                                .on_press(self.click(cx, |s, _, cx| {
                                    s.packs.member = None;
                                    s.reset_input("members");
                                    cx.notify();
                                })),
                        )
                        .child(label(category_title, 14., p.text)),
                )
                .child(member_search);
            if members_count == 0 {
                let raw_query = self.input_value("members", cx);
                let trimmed = raw_query.trim();
                let empty_row = if !trimmed.is_empty() {
                    self.empty_state(
                        "routing-members-no-results",
                        EmptySize::Row,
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
                left = left.child(empty_row);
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
                                let old = member
                                    .category
                                    .as_deref()
                                    .map(|v| s.packs.route_cache.category_label(v));
                                Some(
                                    div().w_full().pb(dp(4.)).child(
                                        row()
                                            .id(("member", i))
                                            .h(dp(38.))
                                            .w_full()
                                            .rounded(radius::inner(radius::CARD, 16.))
                                            .cursor_pointer()
                                            .px(dp(12.))
                                            .gap(dp(8.))
                                            .hover(move |d| d.bg(p.surface))
                                            .child(p.check(checked))
                                            .child(
                                                p.truncated(
                                                    member.name.clone(),
                                                    13.,
                                                    FontWeight::NORMAL,
                                                    p.ink,
                                                )
                                                .flex_1(),
                                            )
                                            .when_some(old, |d, name| d.child(p.badge(name)))
                                            .on_press(s.click(cx, move |s, _, cx| {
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
                                                                &[
                                                                    ("app", app_name),
                                                                    ("target", target_name),
                                                                ],
                                                            );
                                                            s.toast_undo(
                                                                msg,
                                                                std::rc::Rc::new(move |s, _, cx| {
                                                                    s.assign(
                                                                        Some(revert.clone()),
                                                                        cx,
                                                                    );
                                                                }),
                                                                cx,
                                                            );
                                                        }
                                                    },
                                                    cx,
                                                );
                                            })),
                                    ),
                                )
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .with_item_height(dp(42.).to_pixels(w.rem_size()))
                .flex_1()
                .min_h_0();
                left = left.child(list);
            }
        } else if r.catalog.categories.is_empty() && !self.packs.route_error {
            left = left.child(
                self.empty_state(
                    "routing-categories-empty",
                    EmptySize::Card,
                    EmptyKind::FirstUse,
                    self.t("emptyStates.firstUse.appCategoryEmptyTitle"),
                )
                .icon("app-window"),
            );
        } else {
            let cat_count = r.catalog.categories.len();
            left = left.child(
                uniform_list(
                    "categories",
                    cat_count,
                    cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                        let p = s.p;
                        let Some(r) = s.packs.routing.as_ref() else {
                            return Vec::new();
                        };
                        let use_current = s.t("appStyles.useCurrent");
                        range
                            .filter_map(|i| {
                                let category = r.catalog.categories.get(i)?;
                                let id = category.id.clone();
                                let count = s
                                    .packs
                                    .route_cache
                                    .category_counts
                                    .get(&id)
                                    .copied()
                                    .unwrap_or(0);
                                let title = s.packs.route_cache.category_label(&id);
                                Some(
                                    row()
                                        .w_full()
                                        .h(dp(66.))
                                        .gap(dp(8.))
                                        .py(dp(11.))
                                        .border_b_1()
                                        .border_color(p.line.opacity(0.65))
                                        .child(
                                            col()
                                                .id(("category-members", i))
                                                .flex_1()
                                                .min_w_0()
                                                .gap(dp(4.))
                                                .cursor_pointer()
                                                .child(
                                                    p.truncated(title, 14., FontWeight::MEDIUM, p.ink),
                                                )
                                                .child(
                                                    p.numeric(
                                                        s.lang.count(
                                                            "appStyles.selectedApps",
                                                            count,
                                                        ),
                                                        12.,
                                                        p.blue,
                                                    )
                                                    .min_w_0()
                                                    .truncate(),
                                                )
                                                .on_press(s.click(cx, move |s, _, cx| {
                                                    s.packs.member = Some(id.clone());
                                                    cx.notify();
                                                })),
                                        )
                                        .child(s.assignment_picker(
                                            i,
                                            category.id.clone(),
                                            r.categories.get(&category.id),
                                            true,
                                            use_current.clone(),
                                            cx,
                                        )),
                                )
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .with_item_height(dp(66.).to_pixels(w.rem_size()))
                .flex_1()
                .min_h_0(),
            );
        }
        let mut right = p
            .card()
            .flex_1()
            .gap(dp(14.))
            .overflow_hidden()
            .child(label(self.t("appStyles.byApp"), 16., p.ink).font_weight(FontWeight::SEMIBOLD))
            .child(search);
        let filtered_count = self.packs.route_cache.filtered_apps.len();
        right = if filtered_count > 0 {
            right.child(
                uniform_list(
                    "apps",
                    filtered_count,
                    cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                        let p = s.p;
                        let Some(r) = s.packs.routing.as_ref() else {
                            return Vec::new();
                        };
                        let use_current = s.t("appStyles.useCurrent");
                        range
                            .filter_map(|pos| {
                                let i = *s.packs.route_cache.filtered_apps.get(pos)?;
                                let entry = r.apps.get(i)?;
                                let app = &entry.app;
                                let inherited = entry
                                    .category
                                    .as_ref()
                                    .and_then(|key| r.categories.get(key))
                                    .and_then(|id| {
                                        s.styles.iter().find(|st| st.id == *id && st.enabled)
                                    })
                                    .map_or_else(
                                        || use_current.clone(),
                                        |pack| {
                                            s.lang.fmt(
                                                "appStyles.inherit",
                                                &[("pack", s.style_label(pack).to_string())],
                                            )
                                        },
                                    );
                                Some(
                                    row()
                                        .w_full()
                                        .h(dp(60.))
                                        .gap(dp(9.))
                                        .py(dp(10.))
                                        .border_b_1()
                                        .border_color(p.line.opacity(0.65))
                                        .child(
                                            row()
                                                .size(dp(30.))
                                                .justify_center()
                                                .flex_shrink_0()
                                                .when_else(
                                                    s.packs.apps.contains_key(&app.id),
                                                    |d| {
                                                        d.child(
                                                            img(s.packs.apps[&app.id].clone())
                                                                .size(dp(30.)),
                                                        )
                                                    },
                                                    |d| d.child(icon("layout", 22., p.muted)),
                                                ),
                                        )
                                        .child(
                                            col()
                                                .flex_1()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .child(p.truncated(
                                                    app.name.clone(),
                                                    13.,
                                                    FontWeight::NORMAL,
                                                    p.ink,
                                                ))
                                                .when_some(entry.category.as_ref(), |d, c| {
                                                    d.child(p.truncated(
                                                        s.packs.route_cache.category_label(c),
                                                        11.,
                                                        FontWeight::NORMAL,
                                                        p.muted,
                                                    ))
                                                }),
                                        )
                                        .child(s.assignment_picker(
                                            i,
                                            app.id.clone(),
                                            entry.style_pack_id.as_ref(),
                                            false,
                                            inherited,
                                            cx,
                                        )),
                                )
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .with_item_height(dp(60.).to_pixels(w.rem_size()))
                .flex_1()
                .min_h_0(),
            )
        } else if needle.is_empty() {
            right.child(
                div().flex_1().flex().items_center().child(
                    self.empty_state(
                        "routing-apps-first-use",
                        EmptySize::Card,
                        EmptyKind::FirstUse,
                        self.t("emptyStates.firstUse.appRoutingTitle"),
                    )
                    .icon("app-window"),
                ),
            )
        } else {
            let raw_query = self.input_value("search", cx);
            right.child(
                self.empty_state(
                    "routing-apps-no-results",
                    EmptySize::Page,
                    EmptyKind::NoResults,
                    self.lang.fmt(
                        "emptyStates.noResults.appsTitle",
                        &[("query", raw_query.trim().to_owned())],
                    ),
                )
                .description(self.t("emptyStates.noResults.appsDesc"))
                .wireframe(Wireframe::NoResults)
                .primary(EmptyAction::new(
                    "clear-app-search",
                    self.t("emptyStates.clearSearch"),
                    self.click(cx, |s, w, cx| {
                        s.reset_input("search");
                        s.focus_input("search", w, cx);
                        cx.notify();
                    }),
                )),
            )
        };
        page = page.child(
            div()
                .flex()
                .min_h_0()
                .flex_1()
                .gap(dp(18.))
                .child(left)
                .child(right),
        );
        page
    }
}
