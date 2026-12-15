use super::*;

impl Styles {
    pub(super) fn routing(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        view.read(ROUTING);
        let routing = view.data(ROUTING);
        let packs = array(view.data(PACKS));
        let has_seen_apps = array(&routing["apps"])
            .iter()
            .any(|entry| flag(entry, "seen"));

        // Header row: title + subtitle left, circular `...` overflow menu top-right (1:1 with web-routing.png).
        let mut do_refresh = false;
        let mut do_clear = false;
        let mut toggle_skip: Option<bool> = None;
        let skip_keys = if cfg!(any(target_os = "macos", windows)) {
            let binding = &view.prefs()["skipAutoStyleHotkey"];
            array(&binding["modifiers"])
                .iter()
                .filter_map(Value::as_str)
                .chain(binding["primary"].as_str())
                .filter(|name| *name != "ModifierChord" && !name.is_empty())
                .collect::<Vec<_>>()
                .join(" + ")
        } else {
            String::new()
        };
        let mut skip_enabled = flag(view.prefs(), "skipAutoStylePickerEnabled");

        ui.horizontal_top(|ui| {
            let header_w = (ui.available_width() - 48.0).max(160.0);
            ui.allocate_ui_with_layout(
                egui::vec2(header_w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    header(ui, view.t("appStyles.title"), view.t("appStyles.priority"));
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                let more = crate::ui::round_button(
                    ui,
                    "line-more-horizontal",
                    view.t("common.refresh"),
                    false,
                );
                crate::ui::overflow_menu(ui, &more).show(|ui| {
                    ui.set_min_width(210.0);
                    if ui
                        .add_enabled(
                            !view.busy("refresh_app_style_catalog"),
                            egui::Button::new(view.t("common.refresh")).frame(false),
                        )
                        .clicked()
                    {
                        do_refresh = true;
                        ui.close();
                    }
                    if ui
                        .add_enabled(
                            has_seen_apps && !view.busy("clear_input_app_history"),
                            egui::Button::new(view.t("appStyles.clearHistory")).frame(false),
                        )
                        .clicked()
                    {
                        do_clear = true;
                        ui.close();
                    }
                    if !skip_keys.is_empty() {
                        ui.separator();
                        ui.label(
                            RichText::new(format!(
                                "{} ({skip_keys})",
                                view.t("settings.shortcuts.skipAutoStyle")
                            ))
                            .size(11.5)
                            .weak(),
                        );
                        if ui
                            .add_enabled(
                                !view.busy("update_setting_fields"),
                                egui::Checkbox::new(
                                    &mut skip_enabled,
                                    view.t("settings.shortcuts.skipAutoStylePicker"),
                                ),
                            )
                            .changed()
                        {
                            toggle_skip = Some(skip_enabled);
                        }
                    }
                });
            });
        });
        if do_refresh {
            view.run("refresh_app_style_catalog", json!({}), &[ROUTING]);
        }
        if do_clear {
            view.confirm(
                view.t("appStyles.clearConfirm").to_owned(),
                "clear_input_app_history",
                json!({}),
                &[ROUTING],
            );
        }
        if let Some(enabled) = toggle_skip {
            view.edit("/skipAutoStylePickerEnabled", json!(enabled));
        }
        ui.add_space(6.0);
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
        let opening = self.member_category.is_none();
        // Equal-height balanced cards matching web-routing.png.
        let gap = 18.0;
        let min_card_h = (ui.available_height() - 16.0).max(400.0);
        if ui.available_width() >= 2.0 * 260.0 + gap {
            ui.spacing_mut().item_spacing.x = gap;
            ui.columns(2, |columns| {
                self.categories(
                    &mut columns[0],
                    view,
                    routing,
                    packs,
                    categories,
                    min_card_h,
                );
                self.apps(
                    &mut columns[1],
                    view,
                    routing,
                    packs,
                    categories,
                    min_card_h,
                );
            });
        } else {
            self.categories(ui, view, routing, packs, categories, 0.0);
            self.apps(ui, view, routing, packs, categories, 0.0);
        }
        if let Some(id) = self.member_category.as_deref() {
            let Some(category) = categories.iter().find(|item| text(item, "id") == id) else {
                self.member_category = None;
                return;
            };
            let title = format!(
                "{} · {}",
                view.t("appStyles.chooseApps"),
                category_name(category, view)
            );
            let busy = assignment_pending(view);
            let close = dialog(
                ui,
                "app-style-members",
                &title,
                700.0,
                view.t("common.close"),
                !busy,
                |ui| {
                    crate::ui::search(
                        ui,
                        &mut self.member_search,
                        view.t("appStyles.searchApps"),
                        view.t("modal.clearSearch"),
                        opening,
                    );
                    membership_grid(ui, view, routing, id, &self.member_search);
                    false
                },
            );
            if close && !assignment_pending(view) {
                self.member_category = None;
                self.member_search.clear();
            }
        }
    }

    fn categories(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        routing: &Value,
        packs: &[Value],
        categories: &[Value],
        min_height: f32,
    ) {
        card(ui, |ui| {
            if min_height > 0.0 {
                ui.set_min_height(min_height);
            }
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(RichText::new(view.t("appStyles.byCategory")).font(crate::ui::semibold(15.0)));
            ui.add_space(6.0);
            for (idx, category) in categories.iter().enumerate() {
                let id = text(category, "id");
                ui.push_id(("category", id), |ui| {
                    let label = category_name(category, view);
                    let current = routing["categories"][id].as_str().unwrap_or_default();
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
                        let button = egui::Button::new(format!("{label}  ›"))
                            .frame(false)
                            .truncate();
                        let hint = view.t("appStyles.appsFor").replace("{{name}}", &label);
                        if ui
                            .allocate_ui_with_layout(
                                egui::vec2(title_width, 36.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.set_min_width(title_width);
                                    ui.set_max_width(title_width);
                                    ui.add_enabled(!assignment_pending(view), button)
                                },
                            )
                            .inner
                            .on_hover_text(hint)
                            .clicked()
                        {
                            self.member_category = Some(id.to_owned());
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
                    if idx + 1 < categories.len() {
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 1.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().hline(
                            rect.x_range(),
                            rect.center().y,
                            egui::Stroke::new(0.5, ui.visuals().window_stroke.color),
                        );
                    }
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
        min_height: f32,
    ) {
        card(ui, |ui| {
            if min_height > 0.0 {
                ui.set_min_height(min_height);
            }
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(RichText::new(view.t("appStyles.byApp")).font(crate::ui::semibold(15.0)));
            ui.add_space(6.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.app_search)
                    .hint_text(view.t("appStyles.searchApps"))
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(6.0);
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
                egui::Frame::new()
                    .fill(ui.visuals().faint_bg_color.gamma_multiply(0.65))
                    .stroke(egui::Stroke::new(0.6, ui.visuals().window_stroke.color))
                    .corner_radius(15)
                    .inner_margin(egui::Margin::symmetric(14, 12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            crate::ui::icon_tile(ui, "layout", true);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(view.t(if search.is_empty() {
                                        "emptyStates.firstUse.appRoutingTitle"
                                    } else {
                                        "appStyles.noApps"
                                    }))
                                    .font(crate::ui::medium(13.0)),
                                )
                                .wrap(),
                            );
                        });
                    });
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
    ui.add_enabled_ui(!assignment_pending(view), |ui| {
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

fn assignment_pending(view: &crate::View<'_>) -> bool {
    view.busy("set_app_style_assignment") || view.loading(ROUTING)
}

use openless_desktop_bridge::routing::{memberships, Member};

fn membership_grid(
    ui: &mut egui::Ui,
    view: &mut crate::View<'_>,
    routing: &Value,
    target: &str,
    query: &str,
) {
    let options = memberships(routing);
    let selected = options
        .values()
        .filter(|item| item.category == target)
        .count();
    let search = query.trim().to_lowercase();
    let mut visible: Vec<_> = options
        .iter()
        .filter(|(id, item)| {
            search.is_empty()
                || item.name.to_lowercase().contains(&search)
                || id.to_lowercase().contains(&search)
        })
        .collect();
    visible.sort_by_cached_key(|(_, item)| (item.category != target, item.name.to_lowercase()));
    let columns = ((ui.available_width() + 10.0) / 206.0)
        .floor()
        .clamp(1.0, 3.0) as usize;
    let height = (ui.ctx().content_rect().height() - 262.0).clamp(96.0, 420.0);
    if visible.is_empty() {
        if search.is_empty() {
            ui.weak(view.t("emptyStates.firstUse.appRoutingTitle"));
        } else {
            ui.weak(
                view.t("emptyStates.noResults.appsTitle")
                    .replace("{{query}}", query.trim()),
            );
        }
    } else {
        egui::ScrollArea::vertical()
            .id_salt(("members", target, &search))
            .max_height(height)
            .show_rows(ui, 38.0, visible.len().div_ceil(columns), |ui, range| {
                for row in range {
                    ui.columns(columns, |cells| {
                        for (cell, &(id, member)) in cells.iter_mut().zip(&visible[row * columns..])
                        {
                            cell.push_id(id, |ui| {
                                if member_button(ui, view, routing, member, target) {
                                    assign(view, routing, id, member, target);
                                }
                            });
                        }
                    });
                }
            });
    }
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        ui.weak(
            view.t("appStyles.selectedApps")
                .replace("{{count}}", &selected.to_string()),
        );
        if assignment_pending(view) {
            ui.spinner();
        }
    });
}

fn member_button(
    ui: &mut egui::Ui,
    view: &crate::View<'_>,
    routing: &Value,
    member: &Member<'_>,
    target: &str,
) -> bool {
    let checked = member.category == target;
    let conflict = !checked && !member.category.is_empty();
    let enabled = !assignment_pending(view);
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 38.0), sense);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, checked, member.name)
    });
    let visuals = ui.visuals();
    let fill = if checked {
        visuals.selection.bg_fill
    } else if enabled && response.hovered() {
        visuals.faint_bg_color
    } else {
        visuals.panel_fill
    };
    ui.painter().rect_filled(rect, 10, fill);
    let box_rect = egui::Rect::from_center_size(
        rect.left_center() + egui::vec2(18.0, 0.0),
        egui::Vec2::splat(17.0),
    );
    let border = if response.has_focus() {
        visuals.selection.stroke
    } else {
        visuals.widgets.hovered.bg_stroke
    };
    ui.painter()
        .rect_stroke(box_rect, 5, border, egui::StrokeKind::Inside);
    if checked || conflict {
        let (icon, color) = if checked {
            ("check", visuals.hyperlink_color)
        } else {
            ("close", visuals.error_fg_color)
        };
        crate::icons::paint(ui, icon, box_rect.center(), 13.0, color);
    }
    let mut bounds = rect;
    bounds.min.x += 35.0;
    bounds.max.x -= 8.0;
    let clipped = crate::ui::line(
        ui,
        bounds,
        member.name,
        crate::ui::medium(13.0),
        visuals.text_color(),
    );
    let clicked = enabled && response.clicked();
    if conflict {
        response.on_hover_text(format!(
            "{} · {}",
            member.name,
            category_label(routing, member.category)
        ));
    } else if clipped {
        response.on_hover_text(member.name);
    }
    clicked
}

fn category_label<'a>(routing: &'a Value, id: &'a str) -> &'a str {
    array(&routing["catalog"]["categories"])
        .iter()
        .find(|item| text(item, "id") == id)
        .map(|category| text(category, "name"))
        .unwrap_or(id)
}

fn assign(
    view: &mut crate::View<'_>,
    routing: &Value,
    id: &str,
    member: &Member<'_>,
    target: &str,
) {
    let current = member.category;
    let assignment = json!({"assignment":{
        "target":"membership", "memberId":id, "category":(current != target).then_some(target)
    }});
    if current.is_empty() || current == target {
        view.run("set_app_style_assignment", assignment, &[ROUTING]);
        return;
    }
    let old_pack = array(view.data(PACKS))
        .iter()
        .find(|pack| pack["id"] == routing["categories"][current])
        .map(|pack| pack_name(pack, view))
        .unwrap_or_else(|| view.t("appStyles.useCurrent").to_owned());
    view.confirm(
        interpolate(
            view.t("appStyles.moveConfirm"),
            &[
                ("app", member.name),
                ("category", category_label(routing, current)),
                ("pack", &old_pack),
                ("target", category_label(routing, target)),
            ],
        ),
        "set_app_style_assignment",
        assignment,
        &[ROUTING],
    );
}
