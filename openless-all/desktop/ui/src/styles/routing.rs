use super::*;
use openless_core::app_style_routing::AppStyleAssignment as Assignment;
use std::collections::BTreeMap;

impl Workspace {
    pub fn routing(&mut self, network: bool, cx: &mut Context<Self>) {
        if self.packs.route_busy {
            return;
        }
        self.packs.route_busy = true;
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
                    Ok(routing) => s.show_routes(routing, cx),
                    Err(e) => s.toast(e.to_string(), true, cx),
                }
                if network {
                    let core = s.desktop.core.clone();
                    s.work(
                        cx,
                        async move { Ok(core.refresh_app_style_catalog().await?) },
                        move |s, result, cx| {
                            if s.packs.route_revision != revision {
                                return;
                            }
                            s.packs.route_error = result.is_err();
                            if let Ok(routing) = result {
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
        if self.packs.route_busy {
            return;
        }
        self.packs.route_busy = true;
        self.packs.route_revision += 1;
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move {
                Ok(match assignment {
                    Some(value) => core.set_app_style_assignment(value)?,
                    None => core.clear_input_app_history()?,
                })
            },
            |s, result, cx| {
                s.packs.route_busy = false;
                match result {
                    Ok(routing) => s.show_routes(routing, cx),
                    Err(error) => s.toast(error.to_string(), true, cx),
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
        let mut choices = vec![(inherit.clone(), current.is_none())];
        let mut ids = vec![None];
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
        let p = self.p;
        let member_search = self.input_search("members", self.t("appStyles.searchApps"), w, cx);
        let search = self.input_search("search", self.t("appStyles.searchApps"), w, cx);
        let needle = self.input_value("search", cx).to_lowercase();
        let header = row()
            .gap(dp(8.))
            .child(p.heading("", self.t("appStyles.title"), self.t("appStyles.priority")))
            .child(
                row()
                    .hover_group("routing-toolbar")
                    .gap(dp(8.))
                    .child(
                        p.tool_in(
                            "reload-catalog",
                            "refresh",
                            self.t("common.refresh"),
                            "routing-toolbar",
                            Placement::Bottom,
                        )
                        .on_press(self.click(cx, |s, _, cx| s.routing(true, cx))),
                    )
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
        let Some(r) = self.packs.routing.as_ref() else {
            if self.packs.route_busy {
                return page.child(
                    row()
                        .flex_1()
                        .gap(dp(16.))
                        .child(
                            p.card()
                                .flex_1()
                                .child(crate::skeleton::list_rows("routing-left-skel", p, 4)),
                        )
                        .child(
                            p.card()
                                .flex_1()
                                .child(crate::skeleton::list_rows("routing-right-skel", p, 4)),
                        ),
                );
            }
            return page.child(self.empty_failed(
                "routing-initial-failed",
                EmptySize::Page,
                ErrorScope::AppRouting,
                "",
                self.packs.route_busy,
                self.click(cx, |s, _, cx| s.routing(true, cx)),
            ));
        };
        let mut members = BTreeMap::new();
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
            members.insert(id, (app.name.clone(), category));
        }
        for app in &r.apps {
            members.insert(
                app.member_id.clone(),
                (app.app.name.clone(), app.category.clone()),
            );
        }
        let category_name = |category: &openless_core::app_catalog::CatalogCategory| {
            category
                .details
                .get("labels")
                .and_then(|map| map[self.lang.code].as_str())
                .unwrap_or(&category.name)
                .to_owned()
        };
        let category_label = |id: &str| {
            r.catalog
                .categories
                .iter()
                .find(|c| c.id == id)
                .map_or_else(|| id.to_owned(), category_name)
        };
        let mut left = p.card().flex_1().gap(dp(14.)).overflow_hidden().child(
            label(self.t("appStyles.byCategory"), 16., p.ink).font_weight(FontWeight::SEMIBOLD),
        );
        if self.packs.route_error {
            if r.catalog.categories.is_empty() {
                left = left.child(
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
                );
            } else {
                left = left.child(paragraph(
                    self.t("appStyles.cachedCatalog"),
                    12.5,
                    p.muted,
                ));
            }
        }
        if let Some(category) = self.packs.member.clone() {
            let query = self.input_value("members", cx).to_lowercase();
            let search = member_search;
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
                        .child(label(category_label(&category), 14., p.text)),
                )
                .child(search);
            let mut list = col().id("membership").gap(dp(3.)).overflow_y_scroll();
            let mut sorted = members
                .into_iter()
                .filter(|(_, (name, _))| name.to_lowercase().contains(&query))
                .collect::<Vec<_>>();
            sorted.sort_by_cached_key(|(_, (name, group))| {
                (group.as_ref() != Some(&category), name.to_lowercase())
            });
            let members_empty = sorted.is_empty();
            for (i, (member_id, (name, prior))) in sorted.into_iter().enumerate() {
                let checked = prior.as_ref() == Some(&category);
                let assignment = Assignment::Membership {
                    member_id,
                    category: (!checked).then(|| category.clone()),
                };
                let old = prior.as_ref().map(|v| category_label(v));
                let pack = prior
                    .as_ref()
                    .and_then(|k| r.categories.get(k))
                    .and_then(|id| self.styles.iter().find(|s| s.id == *id))
                    .map_or_else(
                        || self.t("appStyles.useCurrent"),
                        |pack| self.style_label(pack),
                    );
                let confirm = old.as_ref().filter(|_| !checked).map(|previous| {
                    self.lang.fmt(
                        "appStyles.moveConfirm",
                        &[
                            ("app", name.clone()),
                            ("category", previous.clone()),
                            ("pack", pack.to_string()),
                            ("target", category_label(&category)),
                        ],
                    )
                });
                list = list.child(
                    row()
                        .id(("member", i))
                        .h(dp(38.))
                        .flex_shrink_0()
                        .rounded(dp(10.))
                        .cursor_pointer()
                        .px(dp(10.))
                        .gap(dp(10.))
                        .hover(move |d| d.bg(p.surface))
                        .child(p.check(checked))
                        .child(label(name, 13., p.ink).flex_1().overflow_hidden())
                        .when_some(old, |d, name| d.child(p.badge(name)))
                        .on_press(self.click(cx, move |s, w, cx| {
                            if let Some(message) = confirm.clone() {
                                let request = assignment.clone();
                                s.dialog(
                                    s.t("appStyles.moveApp"),
                                    message,
                                    s.t("appStyles.moveHere"),
                                    vec![],
                                    w,
                                    cx,
                                    move |s, _, _, cx| {
                                        s.confirmed(cx);
                                        s.assign(Some(request.clone()), cx);
                                    },
                                );
                            } else {
                                s.assign(Some(assignment.clone()), cx);
                            }
                        })),
                );
            }
            if members_empty {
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
                .icon("app-window")
                .primary(EmptyAction::new(
                    "reload-categories",
                    self.t("common.refresh"),
                    self.click(cx, |s, _, cx| s.routing(true, cx)),
                )),
            );
        } else {
            left = left.child(
                col()
                    .id("categories")
                    .flex_1()
                    .overflow_y_scroll()
                    .children(
                        r.catalog
                            .categories
                            .iter()
                            .enumerate()
                            .map(|(i, category)| {
                                let id = category.id.clone();
                                let count = members
                                    .values()
                                    .filter(|(_, v)| v.as_ref() == Some(&id))
                                    .count();
                                row()
                                    .gap(dp(8.))
                                    .py(dp(11.))
                                    .min_h(dp(66.))
                                    .flex_shrink_0()
                                    .border_b_1()
                                    .border_color(p.line.opacity(0.65))
                                    .child(
                                        col()
                                            .id(("category-members", i))
                                            .flex_1()
                                            .gap(dp(4.))
                                            .cursor_pointer()
                                            .child(
                                                label(category_name(category), 14., p.ink)
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .overflow_hidden(),
                                            )
                                            .child(
                                                label(
                                                    self.lang
                                                        .count("appStyles.selectedApps", count),
                                                    12.,
                                                    p.blue,
                                                )
                                                .overflow_hidden(),
                                            )
                                            .on_press(self.click(cx, move |s, _, cx| {
                                                s.packs.member = Some(id.clone());
                                                cx.notify();
                                            })),
                                    )
                                    .child(self.assignment_picker(
                                        i,
                                        category.id.clone(),
                                        r.categories.get(&category.id),
                                        true,
                                        self.t("appStyles.useCurrent"),
                                        cx,
                                    ))
                            }),
                    ),
            );
        }
        let mut right = p
            .card()
            .flex_1()
            .gap(dp(14.))
            .overflow_hidden()
            .child(label(self.t("appStyles.byApp"), 16., p.ink).font_weight(FontWeight::SEMIBOLD))
            .child(search);
        let mut list = col().id("apps").flex_1().overflow_y_scroll();
        let mut found = false;
        for (i, entry) in r
            .apps
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.app.name.to_lowercase().contains(&needle))
        {
            found = true;
            let app = &entry.app;
            let inherited = entry
                .category
                .as_ref()
                .and_then(|key| r.categories.get(key))
                .and_then(|id| self.styles.iter().find(|s| s.id == *id && s.enabled))
                .map_or_else(
                    || self.t("appStyles.useCurrent"),
                    |pack| {
                        self.lang.fmt(
                            "appStyles.inherit",
                            &[("pack", self.style_label(pack).to_string())],
                        )
                    },
                );
            list = list.child(
                row()
                    .gap(dp(9.))
                    .py(dp(10.))
                    .min_h(dp(60.))
                    .border_b_1()
                    .border_color(p.line.opacity(0.65))
                    .flex_shrink_0()
                    .when_else(
                        self.packs.apps.contains_key(&app.id),
                        |d| d.child(img(self.packs.apps[&app.id].clone()).size(dp(30.))),
                        |d| d.child(icon("layout", 22., p.muted)),
                    )
                    .child(
                        col()
                            .flex_1()
                            .overflow_hidden()
                            .child(label(app.name.clone(), 13., p.ink))
                            .when_some(entry.category.as_ref(), |d, c| {
                                d.child(label(category_label(c), 11., p.muted))
                            }),
                    )
                    .child(self.assignment_picker(
                        i,
                        app.id.clone(),
                        entry.style_pack_id.as_ref(),
                        false,
                        inherited,
                        cx,
                    )),
            );
        }
        right = if found {
            right.child(list)
        } else if needle.is_empty() {
            right.child(
                div().flex_1().flex().items_center().child(
                    self.empty_state(
                        "routing-apps-first-use",
                        EmptySize::Card,
                        EmptyKind::FirstUse,
                        self.t("emptyStates.firstUse.appRoutingTitle"),
                    )
                    .icon("app-window")
                    .primary(EmptyAction::new(
                        "refresh-apps",
                        self.t("common.refresh"),
                        self.click(cx, |s, _, cx| s.routing(true, cx)),
                    )),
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
