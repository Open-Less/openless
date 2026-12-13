use super::*;

impl Styles {
    pub(super) fn routing(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        view.read(ROUTING);
        header(ui, view.t("appStyles.title"), view.t("appStyles.priority"));
        let routing = view.data(ROUTING);
        let packs = array(view.data(PACKS));
        ui.horizontal_wrapped(|ui| {
            if action(
                ui,
                view,
                "refresh_app_style_catalog",
                "common.refresh",
                true,
            ) {
                view.run("refresh_app_style_catalog", json!({}), &[ROUTING]);
            }
            if action(
                ui,
                view,
                "clear_input_app_history",
                "appStyles.clearHistory",
                array(&routing["apps"])
                    .iter()
                    .any(|entry| flag(entry, "seen")),
            ) {
                view.confirm(
                    view.t("appStyles.clearConfirm").to_owned(),
                    "clear_input_app_history",
                    json!({}),
                    &[ROUTING],
                );
            }
        });
        if cfg!(any(target_os = "macos", windows)) {
            let binding = &view.prefs()["skipAutoStyleHotkey"];
            let keys = array(&binding["modifiers"])
                .iter()
                .filter_map(Value::as_str)
                .chain(binding["primary"].as_str())
                .filter(|name| *name != "ModifierChord" && !name.is_empty())
                .collect::<Vec<_>>()
                .join(" + ");
            if !keys.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(view.t("settings.shortcuts.skipAutoStyle"));
                    ui.monospace(keys);
                    let mut enabled = flag(view.prefs(), "skipAutoStylePickerEnabled");
                    if ui
                        .add_enabled(
                            !view.busy("update_setting_fields"),
                            egui::Checkbox::new(
                                &mut enabled,
                                view.t("settings.shortcuts.skipAutoStylePicker"),
                            ),
                        )
                        .changed()
                    {
                        view.edit("skipAutoStylePickerEnabled", json!(enabled));
                    }
                });
            }
        }
        if routing.is_null() {
            pending(ui, view, ROUTING, "appStyles.catalogUnavailable");
            return;
        }
        view.query(
            images::APPS,
            images::APPS,
            json!({"revision":view.revision(ROUTING)}),
        );
        let categories = array(&routing["catalog"]["categories"]);
        // Each column needs room for a category, its picker and the panel margins.
        let gap = 18.0;
        if ui.available_width() >= 2.0 * 260.0 + gap {
            ui.spacing_mut().item_spacing.x = gap;
            ui.columns(2, |columns| {
                self.categories(&mut columns[0], view, routing, packs, categories);
                self.apps(&mut columns[1], view, routing, packs, categories);
            });
        } else {
            self.categories(ui, view, routing, packs, categories);
            self.apps(ui, view, routing, packs, categories);
        }
    }

    fn categories(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        routing: &Value,
        packs: &[Value],
        categories: &[Value],
    ) {
        card(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(RichText::new(view.t("appStyles.byCategory")).font(crate::ui::semibold(15.0)));
            ui.add_space(6.0);
            for category in categories {
                let id = text(category, "id");
                ui.push_id(("category", id), |ui| {
                    let label = category_name(category, view);
                    let current = routing["categories"][id].as_str().unwrap_or_default();
                    let expanded = self.member_category.as_deref() == Some(id);
                    let width = ui.available_width();
                    let inline = width >= 215.0;
                    let title_width = if inline {
                        ((width - 10.0) * 0.375).floor()
                    } else {
                        width
                    };
                    let picker_width = if inline {
                        width - title_width - 10.0
                    } else {
                        width
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().button_padding.x = 3.0;
                        let arrow = if expanded { "⌄" } else { "›" };
                        let button = egui::Button::new(format!("{label}  {arrow}"))
                            .frame(false)
                            .truncate();
                        if ui
                            .add_sized([title_width, 36.0], button)
                            .on_hover_text(format!("{label} · {}", view.t("appStyles.chooseApps")))
                            .clicked()
                        {
                            self.member_category = (!expanded).then(|| id.to_owned());
                            self.member_search.clear();
                        }
                        let selected = ui
                            .allocate_ui_with_layout(
                                egui::vec2(picker_width, 36.0),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    pack_picker(
                                        ui,
                                        view,
                                        packs,
                                        current,
                                        view.t("appStyles.useCurrent"),
                                    )
                                },
                            )
                            .inner;
                        if let Some(selected) = selected {
                            let assignment =
                                json!({"target":"category", "category":id, "stylePackId":selected});
                            view.run(
                                "set_app_style_assignment",
                                json!({"assignment":assignment}),
                                &[ROUTING],
                            );
                        }
                    });
                    if self.member_category.as_deref() == Some(id) {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.member_search)
                                .hint_text(view.t("appStyles.searchApps"))
                                .desired_width(f32::INFINITY),
                        );
                        let search = self.member_search.trim().to_lowercase();
                        for client in array(&routing["catalog"]["clients"]) {
                            if !text(client, "canonicalClientId").is_empty()
                                || !identifiable(client)
                            {
                                continue;
                            }
                            let member_id = format!("catalog:{}", text(client, "id"));
                            if array(&routing["apps"])
                                .iter()
                                .any(|entry| text(entry, "memberId") == member_id)
                            {
                                continue;
                            }
                            let membership = routing["memberships"]
                                .get(&member_id)
                                .unwrap_or(&client["category"]);
                            member(
                                ui,
                                view,
                                routing,
                                categories,
                                packs,
                                &member_id,
                                text(client, "name"),
                                membership.as_str().unwrap_or_default(),
                                id,
                                &search,
                            );
                        }
                        for entry in array(&routing["apps"]) {
                            member(
                                ui,
                                view,
                                routing,
                                categories,
                                packs,
                                text(entry, "memberId"),
                                text(&entry["app"], "name"),
                                text(entry, "category"),
                                id,
                                &search,
                            );
                        }
                    }
                    ui.separator();
                });
            }
            if categories.is_empty() {
                ui.weak(view.t("appStyles.catalogUnavailable"));
            }
        });
    }

    fn apps(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        routing: &Value,
        packs: &[Value],
        categories: &[Value],
    ) {
        card(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(RichText::new(view.t("appStyles.byApp")).font(crate::ui::semibold(15.0)));
            ui.add_space(6.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.app_search)
                    .hint_text(view.t("appStyles.searchApps"))
                    .desired_width(f32::INFINITY),
            );
            let search = self.app_search.trim().to_lowercase();
            let stamp = (view.revision(ROUTING), search.clone());
            let apps = array(&routing["apps"]);
            if self.app_stamp.as_ref() != Some(&stamp) {
                self.app_indices = apps
                    .iter()
                    .enumerate()
                    .filter(|(_, entry)| {
                        ["name", "id"].iter().any(|field| {
                            text(&entry["app"], field).to_lowercase().contains(&search)
                        })
                    })
                    .map(|(index, _)| index)
                    .collect();
                self.app_indices
                    .sort_by_cached_key(|index| text(&apps[*index]["app"], "name").to_lowercase());
                self.app_stamp = Some(stamp);
            }
            for index in &self.app_indices {
                let Some(entry) = apps.get(*index) else {
                    continue;
                };
                ui.push_id(text(&entry["app"], "id"), |ui| {
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        self.images.app(ui, view, text(&entry["app"], "id"));
                        ui.strong(text(&entry["app"], "name")).on_hover_text(text(&entry["app"], "id"));
                    });
                    let category = text(entry, "category");
                    if let Some(category) = categories.iter().find(|item| text(item, "id") == category) {
                        ui.weak(category_name(category, view));
                    }
                    let inherited_pack = routing["categories"][category].as_str().and_then(|id| packs.iter().find(|pack| text(pack, "id") == id && flag(pack, "enabled")));
                    let inherit = inherited_pack.map(|pack| interpolate(view.t("appStyles.inherit"), &[("pack", &pack_name(pack, view))])).unwrap_or_else(|| view.t("appStyles.useCurrent").to_owned());
                    if let Some(selected) = pack_picker(ui, view, packs, text(entry, "stylePackId"), &inherit) {
                        view.run("set_app_style_assignment", json!({"assignment":{"target":"app","appId":entry["app"]["id"],"stylePackId":selected}}), &[ROUTING]);
                    }
                });
            }
            if self.app_indices.is_empty() {
                ui.weak(view.t(if search.is_empty() {
                    "appStyles.empty"
                } else {
                    "appStyles.noApps"
                }));
            }
        });
    }
}

fn pack_picker(
    ui: &mut egui::Ui,
    view: &crate::View<'_>,
    packs: &[Value],
    current: &str,
    inherit: &str,
) -> Option<Value> {
    let current_pack = packs.iter().find(|pack| text(pack, "id") == current);
    let label = if current.is_empty() {
        inherit.to_owned()
    } else if let Some(pack) = current_pack {
        if flag(pack, "enabled") {
            pack_name(pack, view)
        } else {
            interpolate(
                view.t("appStyles.unavailablePack"),
                &[("pack", &pack_name(pack, view))],
            )
        }
    } else {
        view.t("appStyles.missingPack").to_owned()
    };
    let mut selected = None;
    ui.add_enabled_ui(!view.busy("set_app_style_assignment"), |ui| {
        egui::ComboBox::from_id_salt("pack")
            .width(ui.available_width().max(1.0))
            .truncate()
            .selected_text(label.as_str())
            .show_ui(ui, |ui| {
                if ui
                    .add(
                        egui::Button::new(inherit)
                            .selected(current.is_empty())
                            .wrap(),
                    )
                    .clicked()
                    && !current.is_empty()
                {
                    selected = Some(Value::Null);
                }
                for pack in packs {
                    if ui
                        .add_enabled(
                            flag(pack, "enabled"),
                            egui::Button::new(pack_name(pack, view))
                                .selected(text(pack, "id") == current)
                                .wrap(),
                        )
                        .clicked()
                        && text(pack, "id") != current
                    {
                        selected = Some(pack["id"].clone());
                    }
                }
            })
            .response
            .on_hover_text(label);
    });
    selected
}

fn category_name(category: &Value, _view: &crate::View<'_>) -> String {
    text(category, "name").to_owned()
}

fn identifiable(client: &Value) -> bool {
    let identifiers = &client["identifiers"];
    if cfg!(target_os = "macos") {
        !array(&identifiers["macosBundleIds"]).is_empty()
            || (!array(&identifiers["macosBundlePrefixes"]).is_empty()
                && !array(&identifiers["installedWebAppNames"]).is_empty())
    } else if cfg!(target_os = "windows") {
        !array(&identifiers["windowsExecutableStems"]).is_empty()
    } else {
        !array(&identifiers["linuxProgramNames"]).is_empty()
            || !array(&identifiers["linuxDesktopIds"]).is_empty()
    }
}

#[allow(clippy::too_many_arguments)]
fn member(
    ui: &mut egui::Ui,
    view: &mut crate::View<'_>,
    routing: &Value,
    categories: &[Value],
    packs: &[Value],
    member_id: &str,
    name: &str,
    current: &str,
    target: &str,
    search: &str,
) {
    if !name.to_lowercase().contains(search) && !member_id.to_lowercase().contains(search) {
        return;
    }
    let mut checked = current == target;
    let label = if !checked && !current.is_empty() {
        let name_of_category = categories
            .iter()
            .find(|item| text(item, "id") == current)
            .map(|item| text(item, "name"))
            .unwrap_or(current);
        format!("{name} · {name_of_category}")
    } else {
        name.to_owned()
    };
    if ui
        .add_enabled(
            !view.busy("set_app_style_assignment"),
            egui::Checkbox::new(&mut checked, label),
        )
        .changed()
    {
        let assignment = json!({"assignment":{"target":"membership","memberId":member_id,"category":if checked { Some(target) } else { None }}});
        if checked && !current.is_empty() && current != target {
            let old_name = categories
                .iter()
                .find(|item| text(item, "id") == current)
                .map(|item| category_name(item, view))
                .unwrap_or_else(|| current.to_owned());
            let new_name = categories
                .iter()
                .find(|item| text(item, "id") == target)
                .map(|item| category_name(item, view))
                .unwrap_or_else(|| target.to_owned());
            let old_pack = packs
                .iter()
                .find(|pack| pack["id"] == routing["categories"][current])
                .map(|pack| pack_name(pack, view))
                .unwrap_or_else(|| view.t("appStyles.useCurrent").to_owned());
            view.confirm(
                interpolate(
                    view.t("appStyles.moveConfirm"),
                    &[
                        ("app", name),
                        ("category", &old_name),
                        ("pack", &old_pack),
                        ("target", &new_name),
                    ],
                ),
                "set_app_style_assignment",
                assignment,
                &[ROUTING],
            );
        } else {
            view.run("set_app_style_assignment", assignment, &[ROUTING]);
        }
    }
}
