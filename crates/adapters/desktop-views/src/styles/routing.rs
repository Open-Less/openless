use super::*;

fn group_name(u: &Ui, group: &RoutingCategory) -> String {
    u.env
        .resources
        .category_name(&group.id)
        .unwrap_or_else(|| group.name.clone())
}
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Scope {
    #[default]
    All,
    Apps,
    Categories,
}
#[derive(Default)]
pub(super) struct Routes {
    selected: Option<StyleDestination>,
    category: Option<String>,
    scope: Scope,
    members: String,
    search: String,
    browser: String,
    domain: String,
}
impl Desktop {
    pub(in crate::styles) fn routes(&self) -> &Routes {
        &self.styles.route
    }
    pub(in crate::styles) fn choose_route(&mut self, destination: StyleDestination) {
        self.styles.route.category = None;
        self.styles.route.members.clear();
        self.styles.route.selected = Some(destination);
    }
    pub(super) fn route_view(&self, u: &Ui, lib: &KnowledgeState) -> Control {
        let routes = self.routes();
        let revision = lib.revision;
        let mut options = vec![(None, u.t("appStyles.useCurrent"))];
        options.extend(self.style_choices());
        let default = u.picker(
            "appStyles.currentDefault",
            options.clone(),
            &lib.active_style,
            move |d, v| d.select_style(revision, v, false),
        );
        let mut top = vec![
            u.col(vec![
                u.title("appStyles.title"),
                u.hint("appStyles.priority"),
            ])
            .gap(5.)
            .grow(),
        ];
        if !u.env.applications.is_empty() {
            top.push(
                u.icon("clear-routes", "appStyles.clearHistory", "trash", |d| {
                    d.confirm("appStyles.clearHistory", "appStyles.clearConfirm", |d| {
                        d.effects.push(Effect::ClearApplicationHistory)
                    })
                }),
            );
        }
        let tabs = u.segments(
            [
                (Scope::All, "appStyles.scopeAll"),
                (Scope::Apps, "appStyles.byApp"),
                (Scope::Categories, "appStyles.byCategory"),
            ]
            .into_iter()
            .map(|(scope, key)| {
                u.segment(key, routes.scope == scope, move |d| {
                    let state = &mut d.styles.route;
                    state.scope = scope;
                    state.selected = None;
                    state.category = None;
                    state.members.clear();
                })
            })
            .collect(),
        );
        let narrow = u.env.width < 980.
            || self
                .preferences()
                .is_some_and(|p| p.settings.desktop.stacked_row_layout);
        let meta = u
            .row(vec![
                u.col(vec![u.glyph("style", 18., u.p.blue)])
                    .size(32., 32.)
                    .fill(u.p.subtle)
                    .round(10.)
                    .align(Align::Center)
                    .justify(Justify::Center),
                u.col(vec![
                    u.heading("appStyles.currentDefault"),
                    u.hint("appStyles.currentDefaultHint"),
                ])
                .gap(2.)
                .grow(),
            ])
            .gap(12.);
        let default = default.style(|l| l.hide_label = true);
        let bar = if narrow {
            u.col(vec![meta, default]).gap(10.)
        } else {
            u.row(vec![meta.grow(), default.width(220.)]).gap(12.)
        };
        let heading = u.col(vec![u.row(top), u.card(vec![bar]).pad(12., 16.)]);
        let mut configured = vec![];
        let mut available = vec![];
        let filter = routes.search.to_lowercase();
        let name = |destination: &StyleDestination| match destination {
            StyleDestination::Application(app) => u
                .env
                .applications
                .iter()
                .find(|(id, _)| id == app)
                .map_or_else(|| app.0.clone(), |(_, name)| name.clone()),
            StyleDestination::BrowserScene { domain, .. } => domain.clone(),
        };
        let mut destinations = lib
            .routing_rules
            .iter()
            .map(|r| r.destination.clone())
            .collect::<Vec<_>>();
        for (id, _) in &u.env.applications {
            let app = StyleDestination::Application(id.clone());
            if !destinations.contains(&app) {
                destinations.push(app)
            }
        }
        for (app, _) in &lib.memberships {
            let app = StyleDestination::Application(app.clone());
            if !destinations.contains(&app) {
                destinations.push(app)
            }
        }
        if routes.scope == Scope::Categories {
            destinations.clear();
        }
        let mut groups = lib
            .categories
            .iter()
            .filter(|g| {
                routes.scope != Scope::Apps && group_name(u, g).to_lowercase().contains(&filter)
            })
            .collect::<Vec<_>>();
        groups.sort_by_key(|g| g.style.is_none());
        let selected = routes.selected.clone().or_else(|| {
            (!narrow && routes.category.is_none())
                .then(|| {
                    destinations
                        .iter()
                        .find(|v| name(v).to_lowercase().contains(&filter))
                        .cloned()
                })
                .flatten()
        });
        let current_group = groups
            .iter()
            .copied()
            .find(|g| Some(&g.id) == routes.category.as_ref())
            .or_else(|| {
                (!narrow && selected.is_none() && filter.is_empty())
                    .then(|| groups.first().copied())
                    .flatten()
            });
        for destination in destinations {
            let label = name(&destination);
            if !label.to_lowercase().contains(&filter) {
                continue;
            }
            let selected = selected.as_ref() == Some(&destination);
            let key = match &destination {
                StyleDestination::Application(id) => ("app", id.0.clone(), String::new()),
                StyleDestination::BrowserScene { browser, domain } => (
                    "site",
                    domain.clone(),
                    browser.as_ref().map(|v| v.0.clone()).unwrap_or_default(),
                ),
            };
            let assigned = lib
                .routing_rules
                .iter()
                .find(|rule| rule.destination == destination)
                .and_then(|r| lib.styles.iter().find(|v| v.id == r.style));
            let mut cells = vec![
                u.app_icon(&label, 32.),
                u.text(&label, 14., Weight::Medium, u.p.ink).grow().lines(1),
            ];
            if let Some(style) = assigned {
                cells.push(
                    u.text(&style.document.name, 11., Weight::Regular, u.p.secondary)
                        .lines(1)
                        .style(|l| l.max_width = Some(104.))
                        .pad(3., 7.)
                        .fill(u.p.surface)
                        .round(7.),
                );
            }
            let items = if assigned.is_some() {
                &mut configured
            } else {
                &mut available
            };
            items.push(
                u.tap(key, label, Kind::ActionGroup(Axis::Row, cells), move |d| {
                    d.choose_route(destination.clone())
                })
                .height(52.)
                .pad(7., 8.)
                .gap(10.)
                .align(Align::Center)
                .round(12.)
                .style(|l| {
                    l.background = selected.then_some(u.p.subtle);
                    l.hover = Some(u.p.hover)
                }),
            );
        }
        for group in groups {
            let id = group.id.clone();
            let title = group_name(u, group);
            let chosen = current_group.is_some_and(|s| s.id == id);
            let mut row = vec![
                u.row(vec![u.glyph("folder", 16., u.p.blue)])
                    .size(32., 32.)
                    .fill(u.p.subtle)
                    .round(9.)
                    .justify(Justify::Center),
                u.text(&title, 14., Weight::Medium, u.p.ink).lines(1).grow(),
            ];
            if let Some(pack) = lib.styles.iter().find(|s| Some(s.id) == group.style) {
                row.push(
                    u.text(&pack.document.name, 11., Weight::Regular, u.p.secondary)
                        .lines(1)
                        .style(|l| l.max_width = Some(96.))
                        .pad(3., 7.)
                        .fill(u.p.surface)
                        .round(7.),
                );
            }
            let target = if group.style.is_some() {
                &mut configured
            } else {
                &mut available
            };
            target.push(
                u.tap(
                    ("category", &group.id),
                    title,
                    Kind::ActionGroup(Axis::Row, row),
                    move |d| {
                        let state = &mut d.styles.route;
                        state.category = Some(id.clone());
                        state.selected = None;
                        state.members.clear();
                    },
                )
                .height(52.)
                .pad(7., 8.)
                .gap(10.)
                .align(Align::Center)
                .round(12.)
                .style(|l| {
                    l.background = chosen.then_some(u.p.subtle);
                    l.hover = Some(u.p.hover)
                }),
            );
        }
        let mut items = vec![];
        for (title, rows) in [
            ("appStyles.configuredRules", configured),
            ("appStyles.searchAndAdd", available),
        ] {
            if !rows.is_empty() {
                items.push(
                    u.row(vec![
                        u.text(u.t(title), 12., Weight::Medium, u.p.secondary)
                            .grow(),
                        u.number(rows.len().to_string(), 12., Weight::Medium, u.p.muted),
                    ])
                    .pad(6., 4.),
                );
                items.extend(rows)
            }
        }
        if items.is_empty() {
            items.push(u.hint("appStyles.noApps"))
        }
        if routes.scope != Scope::Categories {
            items.push(u.button("appStyles.browserScene", Button::Secondary, |d| {
                d.dialog("appStyles.browserScene", |d, u| {
                    let browser = &d.styles.route.browser;
                    let domain = &d.styles.route.domain;
                    vec![
                        u.field("appStyles.browser", browser, |d, v| {
                            d.styles.route.browser = v
                        }),
                        u.field("appStyles.domain", domain, |d, v| d.styles.route.domain = v),
                        u.footer(vec![
                            u.button("common.cancel", Button::Secondary, Desktop::cancel_dialog),
                            u.button("common.add", Button::Primary, |d| {
                                let browser = std::mem::take(&mut d.styles.route.browser);
                                let domain = std::mem::take(&mut d.styles.route.domain);
                                d.choose_route(StyleDestination::BrowserScene {
                                    browser: (!browser.is_empty())
                                        .then_some(ApplicationId(browser)),
                                    domain,
                                });
                                d.modal = None;
                            })
                            .active_if(!domain.is_empty()),
                        ]),
                    ]
                })
            }));
        }
        let mut split = vec![];
        if !narrow || selected.is_none() && current_group.is_none() {
            let search = u
                .field("appStyles.searchPlaceholder", &routes.search, |d, v| {
                    let route = &mut d.styles.route;
                    route.search = v;
                    route.selected = None;
                    route.category = None;
                    route.members.clear();
                })
                .style(|l| l.hide_label = true);
            let list = u
                .card(vec![
                    search,
                    tabs,
                    u.col(items).gap(2.).scroll("route-list"),
                ])
                .gap(12.)
                .pad(12., 12.)
                .style(|l| l.clip = true);
            split.push(if narrow {
                list.grow()
            } else {
                list.width(320.)
            });
        }
        if let Some(group) = current_group {
            split.push(self.category_detail(u, lib, group, options, narrow));
        } else if let Some(destination) = selected {
            let existing = lib
                .routing_rules
                .iter()
                .find(|r| r.destination == destination)
                .cloned();
            let current = existing.as_ref().map(|r| r.style);
            let mut detail = vec![];
            if narrow {
                detail.push(u.button("modal.back", Button::Ghost, |d| {
                    d.styles.route.selected = None
                }))
            }
            let mut meta = vec![
                u.text(name(&destination), 18., Weight::Semibold, u.p.ink)
                    .lines(1),
            ];
            let icon = u
                .row(vec![u.app_icon(&name(&destination), 24.)])
                .size(40., 40.)
                .justify(Justify::Center)
                .round(10.)
                .fill(u.p.surface);
            if let StyleDestination::Application(app) = &destination
                && let Some((_, category)) = lib.memberships.iter().find(|(a, _)| a == app)
                && let Some(group) = lib.categories.iter().find(|c| &c.id == category)
            {
                let pack = options
                    .iter()
                    .find(|(id, _)| *id == group.style)
                    .map(|v| v.1.clone())
                    .unwrap_or_else(|| u.t("appStyles.missingPack"));
                options[0].1 = u.fmt("appStyles.inherit", &[("pack", pack)]);
                meta.push(u.text(group_name(u, group), 13., Weight::Medium, u.p.secondary));
            }

            if meta.len() == 1 {
                meta.push(u.hint("appStyles.byApp"))
            }
            let rule = existing.clone();
            let prompt = u.fmt("appStyles.selectFor", &[("name", name(&destination))]);
            let picker = u
                .picker("appStyles.selectFor", options, &current, move |d, v| {
                    let change = match (rule.clone(), v) {
                        (Some(r), None) => KnowledgeChange::DeleteRoutingRule(r.id),
                        (previous, Some(style)) => {
                            let mut next = previous.unwrap_or_else(|| StyleRoutingRule {
                                id: StyleRuleId(d.library_id(|lib, id| {
                                    lib.routing_rules.iter().any(|r| r.id.0 == id)
                                })),
                                destination: destination.clone(),
                                style,
                                enabled: true,
                                priority: 0,
                            });
                            next.style = style;
                            KnowledgeChange::SaveRoutingRule(next)
                        }
                        (None, None) => return,
                    };
                    d.library_change(revision, vec![change]);
                })
                .named(prompt)
                .style(|l| l.hide_label = true);
            let caption = u.row(vec![icon, u.col(meta).gap(4.).grow()]).gap(12.);
            detail.push(if narrow {
                u.col(vec![caption, picker])
            } else {
                u.row(vec![caption.grow(), picker.width(220.)]).gap(12.)
            });
            detail.push(
                u.text(u.t("appStyles.priority"), 12.5, Weight::Regular, u.p.muted)
                    .style(|l| l.max_width = Some(650.)),
            );
            split.push(u.card(detail).grow());
        } else if !narrow {
            split.push(
                u.empty("emptyStates.firstUse.appRoutingTitle", "appStyles.empty")
                    .grow(),
            );
        }
        u.col(vec![
            heading,
            u.row(split).align(Align::Stretch).gap(16.).grow(),
        ])
    }
    fn category_detail(
        &self,
        u: &Ui,
        lib: &KnowledgeState,
        group: &RoutingCategory,
        styles: Vec<(Option<StyleId>, String)>,
        narrow: bool,
    ) -> Control {
        let revision = lib.revision;
        let mut rows = vec![];
        if narrow {
            rows.push(u.button("modal.back", Button::Ghost, |d| {
                d.styles.route.category = None
            }))
        }
        let category = group.clone();
        let caption = u.fmt("appStyles.selectFor", &[("name", group_name(u, group))]);
        let picker = u
            .picker(
                "appStyles.selectFor",
                styles.clone(),
                &group.style,
                move |d, v| {
                    let mut next = category.clone();
                    next.style = v;
                    d.library_change(revision, vec![KnowledgeChange::SaveCategory(next)])
                },
            )
            .named(caption)
            .style(|l| l.hide_label = true);
        let count = lib
            .memberships
            .iter()
            .filter(|(_, category)| category == &group.id)
            .count();
        let title = u
            .col(vec![
                u.text(group_name(u, group), 18., Weight::Semibold, u.p.ink),
                u.text(
                    u.count("appStyles.selectedApps", count),
                    12.,
                    Weight::Regular,
                    u.p.muted,
                ),
            ])
            .gap(3.);
        rows.push(if narrow {
            u.col(vec![title, picker])
        } else {
            u.row(vec![title.grow(), picker.width(220.)])
        });
        rows.push(u.divider());
        let search = &self.routes().members;
        rows.push(u.row(vec![
                u.heading("appStyles.chooseApps").grow(),
                u.field("appStyles.searchApps", search, |d, v| {
                    d.styles.route.members = v
                })
                .style(|l| l.hide_label = true)
                .width(180.),
            ]));

        let mut apps = u.env.applications.clone();
        for (app, _) in &lib.memberships {
            if !apps.iter().any(|(v, _)| v == app) {
                apps.push((app.clone(), app.0.clone()))
            }
        }
        let query = search.to_lowercase();
        apps.retain(|(id, name)| {
            name.to_lowercase().contains(&query) || id.0.to_lowercase().contains(&query)
        });
        if apps.is_empty() {
            rows.push(u.hint("appStyles.noApps"))
        }
        for (app, name) in apps {
            let member = lib
                .memberships
                .iter()
                .find(|(a, _)| a == &app)
                .map(|(_, v)| v);
            let checked = member == Some(&group.id);
            let target = (!checked).then(|| group.id.clone());
            let previous = lib.categories.iter().find(|c| Some(&c.id) == member);
            let confirm = previous.filter(|_| !checked).map(|old| {
                vec![
                    ("app", name.clone()),
                    ("category", group_name(u, old)),
                    (
                        "pack",
                        styles
                            .iter()
                            .find(|v| v.0 == old.style)
                            .map(|v| v.1.clone())
                            .unwrap_or_default(),
                    ),
                    ("target", group_name(u, group)),
                ]
            });
            let change = KnowledgeChange::SetMembership {
                application: app.clone(),
                category: target,
            };
            rows.push(
                u.row(vec![
                    u.app_icon(&name, 28.),
                    u.tap(
                        ("membership", app.0),
                        name,
                        Kind::Toggle(checked),
                        move |d| {
                            let change = change.clone();
                            if let Some(args) = &confirm {
                                d.confirm_with(
                                    "appStyles.moveApp",
                                    "appStyles.moveConfirm",
                                    args.clone(),
                                    move |d| d.library_change(revision, vec![change.clone()]),
                                )
                            } else {
                                d.library_change(revision, vec![change])
                            }
                        },
                    )
                    .grow(),
                ])
                .gap(10.)
                .height(44.),
            );
        }
        u.card(rows).scroll("category-detail")
    }
    pub(crate) fn routing(&self, u: &Ui) -> Control {
        self.library
            .as_ref()
            .map_or_else(|| u.loading(), |lib| self.route_view(u, lib))
    }
}
