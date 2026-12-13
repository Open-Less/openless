use super::*;
use gpui::{Entity, Subscription, anchored, deferred, point, rgba};
use gpui_component::input::{Input, InputEvent, InputState};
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
            .overflow_y_scroll();
        if visible.is_empty() {
            rows = rows.child(self.label(self.t("appStyles.noApps")).p_4());
        }
        for (i, (id, (name, category))) in visible.into_iter().enumerate() {
            let active = category.as_deref() == Some(target);
            let to = target.to_owned();
            rows = rows.child(
                self.row()
                    .id(("member", i))
                    .tab_stop(true)
                    .cursor_pointer()
                    .min_h(px(40. * s))
                    .px_2()
                    .rounded_md()
                    .hover(move |r| r.bg(colors.active))
                    .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                    .when_some(category.as_deref().filter(|_| !active), |row, source| {
                        row.child(self.label(self.category_name(routing, source)))
                    })
                    .when(active, |row| {
                        row.child(crate::assets::icon("check").text_color(colors.accent))
                    })
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.move_member(id.clone(), &name, category.as_deref(), &to, window, cx)
                    })),
            );
        }
        let close = state.clone();
        let outside = state.clone();
        let escape = state.clone();
        let panel = self
            .card()
            .id("membership-panel")
            .occlude()
            .shadow_lg()
            .w(px(465. * s))
            .max_w(gpui::relative(0.92))
            .h(px(525. * s))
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
                        self.t("appStyles.appsFor")
                            .replace("{{name}}", &self.category_name(routing, target)),
                    )
                    .child(self.icon_button(
                        "close-members",
                        "x",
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
            .child(
                Input::new(&picker.query)
                    .prefix(crate::assets::icon("search"))
                    .cleanable(true),
            )
            .child(rows)
            .child(
                self.label(
                    self.t("appStyles.selectedApps")
                        .replace("{{count}}", &selected.to_string()),
                ),
            )
            .when_some(self.notice.clone(), |node, notice| {
                node.child(self.label(notice))
            });
        let overlay = div()
            .occlude()
            .w(size.width)
            .h(size.height)
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(panel);
        deferred(anchored().position(point(px(0.), px(0.))).child(overlay))
            .with_priority(2)
            .into_any_element()
    }

    pub(in crate::desktop) fn app_styles(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let s = self.scale();
        let narrow = self.content_width(window) < 615.;
        let picker = window.use_state(cx, Picker::new);
        let mut page = div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(14. * s))
            .child(
                self.row()
                    .child(
                        self.label(self.t("appStyles.priority"))
                            .flex_1()
                            .text_size(px(13. * s)),
                    )
                    .child(self.icon_button(
                        "catalog-refresh",
                        "refresh",
                        self.t("common.refresh"),
                        cx,
                        |view, _, cx| {
                            let backend = view.backend.clone();
                            view.perform(cx, async move {
                                backend.refresh_app_style_catalog().await?;
                                Ok(())
                            });
                        },
                    ))
                    .child(self.icon_button(
                        "clear-apps",
                        "trash",
                        self.t("appStyles.clearHistory"),
                        cx,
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
                    )),
            );
        let Some(routing) = self.data.routing.as_ref() else {
            return page.child(self.label(self.t(if self.loading {
                "common.loading"
            } else {
                "appStyles.catalogUnavailable"
            })));
        };
        let mut groups = div()
            .id("routing-groups")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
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
            apps = apps.child(
                self.label(self.t(if query.is_empty() {
                    "appStyles.empty"
                } else {
                    "appStyles.noApps"
                }))
                .p_4(),
            );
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
                self.row()
                    .min_h(px(56. * s))
                    .py_1()
                    .border_b_1()
                    .border_color(self.colors.line)
                    .child(
                        div()
                            .min_w_0()
                            .w(gpui::relative(0.42))
                            .child(div().truncate().child(app.app.name.clone()))
                            .when_some(app.category.as_deref(), |node, id| {
                                node.child(self.label(self.category_name(routing, id)).truncate())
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
                    .text_size(px(16. * s))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.t(key)),
            )
        };
        page = page.child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .gap(px(18. * s))
                .when(narrow, |node| node.flex_col())
                .child(panel("appStyles.byCategory").child(groups))
                .child(
                    panel("appStyles.byApp")
                        .child(
                            Input::new(&self.input)
                                .prefix(crate::assets::icon("search"))
                                .cleanable(true),
                        )
                        .child(apps),
                ),
        );
        if let Some(category) = picker.read(cx).category.clone() {
            page = page.child(self.member_picker(picker, &category, routing, window, cx));
        }
        page
    }
}
