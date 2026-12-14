use super::super::components::{ActionMenuItem, EmptyStateKind};
use super::super::theme::{RADIUS_CONTROL, RADIUS_DIALOG};
use super::*;
use gpui::{Entity, Subscription, anchored, deferred, point};
use gpui_component::input::{InputEvent, InputState};
use openless_core::app_style_routing::{AppStyleAssignment, AppStyleRouting};
use std::collections::BTreeMap;

struct Picker {
    category: Option<String>,
    query: Entity<InputState>,
    _events: Subscription,
}

impl Picker {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx));
        let events = cx.subscribe(&query, |_, _, _: &InputEvent, cx| cx.notify());
        Self {
            category: None,
            query,
            _events: events,
        }
    }
}

impl Desktop {
    fn category_name(&self, routing: &AppStyleRouting, id: &str) -> String {
        let Some(category) = routing.catalog.categories.iter().find(|c| c.id == id) else {
            return id.to_owned();
        };
        let locale = if self.settings.locale == "system" {
            sys_locale::get_locale().unwrap_or_default()
        } else {
            self.settings.locale.clone()
        };
        category
            .details
            .get("labels")
            .and_then(|labels| labels.get(&locale).or_else(|| labels.get(self.language())))
            .and_then(serde_json::Value::as_str)
            .unwrap_or(&category.name)
            .to_owned()
    }

    fn assigned_pack(&self, id: &str) -> String {
        match self.data.packs.iter().find(|p| p.id == id) {
            Some(pack) if pack.enabled => self.pack_name(pack),
            Some(pack) => self
                .t("appStyles.unavailablePack")
                .replace("{{pack}}", &self.pack_name(pack)),
            None => self.t("appStyles.missingPack"),
        }
    }

    fn assignment_menu(
        &self,
        category: bool,
        key: String,
        selected: Option<&String>,
        inherit: String,
        cx: &Context<Self>,
    ) -> AnyElement {
        let label = selected
            .map(|id| self.assigned_pack(id))
            .unwrap_or_else(|| inherit.clone());
        let mut items = vec![(String::new(), inherit)];
        for pack in self.data.packs.iter().filter(|p| p.enabled) {
            items.push((pack.id.clone(), self.pack_name(pack)));
        }
        let id = gpui::SharedString::from(format!("assign-{category}-{key}"));
        self.value_menu(
            id,
            label,
            selected.cloned().unwrap_or_default(),
            items,
            cx,
            move |view, value, cx| {
                let style_pack_id = (!value.is_empty()).then_some(value);
                let change = if category {
                    AppStyleAssignment::Category {
                        category: key.clone(),
                        style_pack_id,
                    }
                } else {
                    AppStyleAssignment::App {
                        app_id: key.clone(),
                        style_pack_id,
                    }
                };
                let backend = view.backend.clone();
                view.perform(cx, async move {
                    backend.set_app_style_assignment(change)?;
                    Ok(())
                });
            },
        )
    }

    fn move_member(
        &mut self,
        member_id: String,
        name: &str,
        from: Option<&str>,
        to: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pending {
            return;
        }
        let Some(routing) = self.data.routing.as_ref() else {
            return;
        };
        let category = (from != Some(to)).then(|| to.to_owned());
        let answer = from.filter(|id| *id != to).map(|origin| {
            let style = routing
                .categories
                .get(origin)
                .map(|id| self.assigned_pack(id))
                .unwrap_or_else(|| self.t("appStyles.useCurrent"));
            let message = self
                .t("appStyles.moveConfirm")
                .replace("{{app}}", name)
                .replace("{{category}}", &self.category_name(routing, origin))
                .replace("{{pack}}", &style)
                .replace("{{target}}", &self.category_name(routing, to));
            window.prompt(
                gpui::PromptLevel::Warning,
                &self.t("appStyles.moveApp"),
                Some(&message),
                &[
                    gpui::PromptButton::ok(self.t("appStyles.moveHere")),
                    gpui::PromptButton::cancel(self.t("common.cancel")),
                ],
                cx,
            )
        });
        let backend = self.backend.clone();
        self.perform(cx, async move {
            if let Some(answer) = answer {
                if answer.await? != 0 {
                    return Ok(());
                }
            }
            let current = backend.app_style_routing()?;
            if let Some(entry) = current
                .apps
                .iter()
                .find(|entry| entry.member_id == member_id)
            {
                if entry.category == category {
                    return Ok(());
                }
            }
            backend.set_app_style_assignment(AppStyleAssignment::Membership {
                member_id,
                category,
            })?;
            Ok(())
        });
    }

    fn member_picker(
        &self,
        state: Entity<Picker>,
        target: &str,
        routing: &AppStyleRouting,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let s = self.scale();
        let size = window.viewport_size();
        let colors = self.colors;
        let picker = state.read(cx);
        let query = picker.query.read(cx).value().trim().to_lowercase();
        let mut members = BTreeMap::new();
        for client in &routing.catalog.clients {
            let ids = &client.identifiers;
            let identifiable = if cfg!(target_os = "macos") {
                !ids.macos_bundle_ids.is_empty()
                    || (!ids.macos_bundle_prefixes.is_empty()
                        && !ids.installed_web_app_names.is_empty())
            } else if cfg!(windows) {
                !ids.windows_executable_stems.is_empty()
            } else {
                !ids.linux_program_names.is_empty() || !ids.linux_desktop_ids.is_empty()
            };
            if !identifiable || client.canonical_client_id.is_some() {
                continue;
            }
            let id = format!("catalog:{}", client.id);
            let category = routing
                .memberships
                .get(&id)
                .cloned()
                .unwrap_or_else(|| Some(client.category.clone()));
            members.insert(id, (client.name.clone(), category));
        }
        for app in &routing.apps {
            members.insert(
                app.member_id.clone(),
                (app.app.name.clone(), app.category.clone()),
            );
        }
        let selected = members
            .values()
            .filter(|(_, category)| category.as_deref() == Some(target))
            .count();
        let mut visible = members
            .into_iter()
            .filter(|(_, (name, _))| name.to_lowercase().contains(&query))
            .collect::<Vec<_>>();
        visible.sort_by_cached_key(|(_, (name, category))| {
            (category.as_deref() != Some(target), name.to_lowercase())
        });
        let mut rows = div()
            .id(gpui::SharedString::from(format!("members-{query}")))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(8. * s));
        if visible.is_empty() {
            rows = rows.child(self.empty_state_row(
                EmptyStateKind::Neutral,
                self.t("appStyles.noApps"),
                None,
            ));
        } else {
            for (row_idx, chunk) in visible.chunks(3).enumerate() {
                let mut line = div().flex().gap(px(8. * s)).w_full();
                for (col_idx, (id, (name, category))) in chunk.iter().enumerate() {
                    let i = row_idx * 3 + col_idx;
                    let active = category.as_deref() == Some(target);
                    let to = target.to_owned();
                    let id = id.clone();
                    let name = name.clone();
                    let category = category.clone();
                    line = line.child(
                        div()
                            .id(("member", i))
                            .tab_index(0)
                            .flex_1()
                            .min_w_0()
                            .min_h(px(58. * s))
                            .px(px(10. * s))
                            .py(px(8. * s))
                            .rounded(px(RADIUS_CONTROL * s))
                            .border_1()
                            .border_color(if active { colors.blue } else { colors.line })
                            .bg(if active {
                                colors.blue_soft
                            } else {
                                colors.surface
                            })
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(6. * s))
                            .hover(move |r| r.border_color(colors.blue))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_size(px(12.5 * s))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(colors.ink)
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .child(name.clone()),
                                    )
                                    .when_some(
                                        category.as_deref().filter(|_| !active),
                                        |col, source| {
                                            col.child(
                                                self.label(self.category_name(routing, source))
                                                    .text_size(px(11. * s))
                                                    .overflow_hidden()
                                                    .whitespace_nowrap(),
                                            )
                                        },
                                    ),
                            )
                            .when(active, |row| {
                                row.child(
                                    crate::assets::icon("check")
                                        .size(px(13. * s))
                                        .text_color(colors.blue)
                                        .flex_shrink_0(),
                                )
                            })
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.move_member(
                                    id.clone(),
                                    &name,
                                    category.as_deref(),
                                    &to,
                                    window,
                                    cx,
                                )
                            })),
                    );
                }
                for _ in chunk.len()..3 {
                    line = line.child(div().flex_1());
                }
                rows = rows.child(line);
            }
        }
        let close = state.clone();
        let outside = state.clone();
        let escape = state.clone();
        let panel = div()
            .id("membership-panel")
            .occlude()
            .flex()
            .flex_col()
            .gap(px(14. * s))
            .p(px(24. * s))
            .rounded(px(RADIUS_DIALOG * s))
            .bg(colors.surface_raised)
            .border_1()
            .border_color(colors.line)
            .shadow(colors.shadow_dialog())
            .w(px(620. * s))
            .max_w(gpui::relative(0.92))
            .h(px(540. * s))
            .max_h(gpui::relative(0.88))
            .capture_key_down(
                cx.listener(move |view, event: &gpui::KeyDownEvent, win, cx| {
                    if event.keystroke.key == "escape" {
                        escape.update(cx, |picker, cx| {
                            picker.category = None;
                            cx.notify();
                        });
                        win.focus(&view.focus);
                        cx.stop_propagation();
                    }
                }),
            )
            .on_mouse_down_out(cx.listener(move |view, _, win, cx| {
                outside.update(cx, |picker, cx| {
                    picker.category = None;
                    cx.notify();
                });
                win.focus(&view.focus);
            }))
            .child(
                self.row()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(17. * s))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.ink)
                            .child(
                                self.t("appStyles.appsFor")
                                    .replace("{{name}}", &self.category_name(routing, target)),
                            ),
                    )
                    .child(self.icon_button(
                        "close-members",
                        "close",
                        self.t("common.close"),
                        cx,
                        move |view, win, cx| {
                            close.update(cx, |picker, cx| {
                                picker.category = None;
                                cx.notify();
                            });
                            win.focus(&view.focus);
                        },
                    )),
            )
            .child(self.search_field(&picker.query))
            .child(rows)
            .child(
                self.label(
                    self.t("appStyles.selectedApps")
                        .replace("{{count}}", &selected.to_string()),
                ),
            )
            .when_some(self.notice.clone(), |node, notice| {
                node.child(self.label(notice).text_color(colors.err))
            });
        let overlay = div()
            .occlude()
            .w(size.width)
            .h(size.height)
            .flex()
            .items_center()
            .justify_center()
            .bg(colors.overlay_bg)
            .child(panel);
        deferred(anchored().position(point(px(0.), px(0.))).child(overlay))
            .with_priority(2)
            .into_any_element()
    }

    pub(in crate::desktop) fn app_styles_header_menu(&self, cx: &Context<Self>) -> AnyElement {
        let items = vec![
            ActionMenuItem::new("catalog-refresh", self.t("common.refresh"), |view, _, cx| {
                let backend = view.backend.clone();
                view.perform(cx, async move {
                    backend.refresh_app_style_catalog().await?;
                    Ok(())
                });
            })
            .icon("refresh"),
            ActionMenuItem::new(
                "clear-apps",
                self.t("appStyles.clearHistory"),
                |view, win, cx| {
                    if view.pending {
                        return;
                    }
                    let answer = win.prompt(
                        gpui::PromptLevel::Warning,
                        &view.t("appStyles.clearHistory"),
                        Some(&view.t("appStyles.clearConfirm")),
                        &[
                            gpui::PromptButton::ok(view.t("common.clear")),
                            gpui::PromptButton::cancel(view.t("common.cancel")),
                        ],
                        cx,
                    );
                    let backend = view.backend.clone();
                    view.perform(cx, async move {
                        if answer.await? == 0 {
                            backend.clear_input_app_history()?;
                        }
                        Ok(())
                    });
                },
            )
            .icon("trash")
            .divider_before()
            .danger(),
        ];
        self.ol_action_menu(
            "app-styles-more",
            "more",
            36.0,
            Corner::TopRight,
            items,
            cx,
        )
    }

    pub(in crate::desktop) fn app_styles(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let s = self.scale();
        let c = self.colors;
        let narrow = self.content_width(window) < 615.;
        let picker = window.use_state(cx, Picker::new);
        let mut page = div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(14. * s))
            .child(
                self.label(self.t("appStyles.priority"))
                    .text_size(px(13. * s))
                    .text_color(c.ink_3),
            );
        let Some(routing) = self.data.routing.as_ref() else {
            if self.loading {
                let skeleton_card = |title: &str| {
                    let mut card = self.card().flex_1().child(
                        div()
                            .text_size(px(15. * s))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.t(title)),
                    );
                    for _ in 0..5 {
                        card = card.child(
                            div()
                                .w_full()
                                .h(px(44. * s))
                                .rounded(px(RADIUS_CONTROL * s))
                                .bg(c.surface_2),
                        );
                    }
                    card
                };
                return page.child(
                    div()
                        .flex()
                        .flex_1()
                        .gap(px(16. * s))
                        .when(narrow, |d| d.flex_col())
                        .child(skeleton_card("appStyles.byCategory"))
                        .child(skeleton_card("appStyles.byApp")),
                );
            }
            let retry = self
                .ol_button_icon(
                    "retry-catalog",
                    "refresh",
                    self.t("common.refresh"),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |view, _, cx| {
                        let backend = view.backend.clone();
                        view.perform(cx, async move {
                            backend.refresh_app_style_catalog().await?;
                            Ok(())
                        });
                    },
                )
                .into_any_element();
            return page.child(self.empty_state_card(
                "layout",
                EmptyStateKind::Neutral,
                self.t("appStyles.catalogUnavailable"),
                None,
                Some(retry),
            ));
        };
        let mut groups = div()
            .id("routing-groups")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        if routing.catalog.categories.is_empty() {
            let retry = self
                .ol_button_icon(
                    "retry-categories",
                    "refresh",
                    self.t_opt("emptyStates.tryAgain")
                        .unwrap_or_else(|| self.t("common.refresh")),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    |view, _, cx| {
                        let backend = view.backend.clone();
                        view.perform(cx, async move {
                            backend.refresh_app_style_catalog().await?;
                            Ok(())
                        });
                    },
                )
                .into_any_element();
            groups = groups.child(self.empty_state_page(
                "info",
                EmptyStateKind::Failed,
                self.t_opt("emptyStates.failed.appStyleCatalogTitle")
                    .unwrap_or_else(|| self.t("appStyles.catalogUnavailable")),
                self.t_opt("emptyStates.failed.appStyleCatalogDesc")
                    .map(gpui::SharedString::from),
                Some(retry),
            ));
        }
        for (i, category) in routing.catalog.categories.iter().enumerate() {
            let name = self.category_name(routing, &category.id);
            let id = category.id.clone();
            let state = picker.clone();
            let entry = self
                .button(("members", i), name, cx, move |view, win, cx| {
                    let hint = view.t("appStyles.searchApps");
                    state.update(cx, |picker, cx| {
                        picker.category = Some(id.clone());
                        picker.query.update(cx, |field, cx| {
                            field.set_value("", win, cx);
                            field.set_placeholder(hint, win, cx);
                            field.focus(win, cx);
                        });
                        cx.notify();
                    });
                })
                .px_1()
                .text_size(px(13. * s))
                .child(crate::assets::icon("chevRight").size(px(12. * s)));
            groups = groups.child(
                self.row()
                    .min_h(px(57. * s))
                    .border_b_1()
                    .border_color(self.colors.line)
                    .child(div().w(gpui::relative(0.39)).child(entry))
                    .child(div().min_w_0().flex_1().child(self.assignment_menu(
                        true,
                        category.id.clone(),
                        routing.categories.get(&category.id),
                        self.t("appStyles.useCurrent"),
                        cx,
                    ))),
            );
        }
        let query = self.input.read(cx).value().trim().to_lowercase();
        let mut apps = div()
            .id(gpui::SharedString::from(format!("app-list-{query}")))
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        let mut list = routing
            .apps
            .iter()
            .filter(|app| app.app.name.to_lowercase().contains(&query))
            .collect::<Vec<_>>();
        list.sort_by_cached_key(|app| app.app.name.to_lowercase());
        if list.is_empty() {
            apps = apps.child(self.empty_state_card(
                "layout",
                EmptyStateKind::Neutral,
                self.t(if query.is_empty() {
                    "appStyles.empty"
                } else {
                    "appStyles.noApps"
                }),
                None,
                None,
            ));
        }
        for app in list {
            let inherited = app
                .category
                .as_ref()
                .and_then(|cat| routing.categories.get(cat))
                .and_then(|id| self.data.packs.iter().find(|p| p.id == *id && p.enabled))
                .map(|p| {
                    self.t("appStyles.inherit")
                        .replace("{{pack}}", &self.pack_name(p))
                })
                .unwrap_or_else(|| self.t("appStyles.useCurrent"));
            apps = apps.child(
                div()
                    .w_full()
                    .min_h(px(58. * s))
                    .mb(px(6. * s))
                    .px(px(12. * s))
                    .py(px(8. * s))
                    .rounded(px(RADIUS_PANEL * s))
                    .bg(c.surface)
                    .border_1()
                    .border_color(c.line)
                    .flex()
                    .items_center()
                    .gap(px(10. * s))
                    .child(
                        div()
                            .min_w_0()
                            .w(gpui::relative(0.42))
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_size(px(13. * s))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .child(app.app.name.clone()),
                            )
                            .when_some(app.category.as_deref(), |node, id| {
                                node.child(
                                    self.label(self.category_name(routing, id))
                                        .text_size(px(11.5 * s))
                                        .overflow_hidden()
                                        .whitespace_nowrap(),
                                )
                            }),
                    )
                    .child(div().flex_1().min_w_0().child(self.assignment_menu(
                        false,
                        app.app.id.clone(),
                        app.style_pack_id.as_ref(),
                        inherited,
                        cx,
                    ))),
            );
        }
        let panel = |key: &str| {
            self.card().flex_1().min_h_0().overflow_hidden().child(
                div()
                    .text_size(px(15. * s))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.t(key)),
            )
        };
        page = page.child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .gap(px(16. * s))
                .when(narrow, |node| node.flex_col())
                .child(panel("appStyles.byCategory").child(groups))
                .child(
                    panel("appStyles.byApp")
                        .child(self.search_field(&self.input))
                        .child(apps),
                ),
        );
        if let Some(category) = picker.read(cx).category.clone() {
            page = page.child(self.member_picker(picker, &category, routing, window, cx));
        }
        page
    }
}
