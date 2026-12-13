use egui::{self, RichText};
use serde_json::{json, Value};

mod editor;
mod images;
mod login;
mod marketplace;
pub(crate) use login::Login;
mod presentation;
mod routing;

const PACKS: &str = "list_style_packs";
const ROUTING: &str = "get_app_style_routing";
const AUTH: &str = "marketplace_auth_status";
const MARKET: &str = "styles.market.list";
const DETAIL: &str = "styles.market.detail";
const LOCAL_INVALIDATE: &[&str] = &[PACKS, ROUTING, "styles.runtime", "get_settings_snapshot"];
const MARKET_INVALIDATE: &[&str] = &[
    MARKET,
    DETAIL,
    "marketplace_my_packs",
    "marketplace_my_likes",
    AUTH,
];

#[derive(Default)]
pub(crate) struct Styles {
    selection: bool,
    images: images::Images,
    editor: Option<editor::Editor>,
    app_search: String,
    member_search: String,
    member_category: Option<String>,
    app_indices: Vec<usize>,
    app_stamp: Option<(u64, String)>,
    market: marketplace::Marketplace,
}

impl Styles {
    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        page: crate::Page,
    ) {
        match page {
            crate::Page::Style | crate::Page::AppStyles | crate::Page::Marketplace => {}
            _ => return,
        }
        view.read(PACKS);
        if page == crate::Page::Style {
            self.images.sync(ui, view);
        }
        egui::ScrollArea::vertical()
            .id_salt(match page {
                crate::Page::Style => "styles.local.scroll",
                crate::Page::AppStyles => "styles.routing.scroll",
                _ => "styles.market.scroll",
            })
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width());
                ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
                match page {
                    crate::Page::Style => self.local(ui, view),
                    crate::Page::AppStyles => self.routing(ui, view),
                    crate::Page::Marketplace => self.market.show(ui, view),
                    _ => {}
                }
            });
    }

    fn local(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        ui.horizontal_top(|ui| {
            let width = (ui.available_width() - 160.0).max(160.0);
            ui.allocate_ui_with_layout(
                egui::vec2(width, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.label(RichText::new(view.t("style.pack.kicker")).size(11.0).weak());
                    header(ui, view.t("style.pack.title"), view.t("style.pack.desc"));
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                let import = egui::Button::new(
                    RichText::new(view.t("style.pack.importZip")).color(egui::Color32::WHITE),
                )
                .fill(egui::Color32::from_rgb(59, 130, 246))
                .corner_radius(18)
                .min_size(egui::vec2(106.0, 38.0))
                .wrap();
                if ui
                    .add_enabled(
                        self.editor.is_none() && !view.busy("import_style_pack_from_zip"),
                        import,
                    )
                    .clicked()
                {
                    view.run("import_style_pack_from_zip", Value::Null, LOCAL_INVALIDATE);
                }
            });
        });
        if let Some(editor) = &mut self.editor {
            if editor.show(ui, view, &mut self.selection) {
                self.editor = None;
            }
            return;
        }
        card(ui, |ui| self.pack_list(ui, view));
    }

    fn pack_list(&mut self, ui: &mut egui::Ui, view: &mut crate::View<'_>) {
        let available = ui.available_width();
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(view.t(if self.selection {
                    "style.pack.selectionListTitle"
                } else {
                    "style.pack.listTitle"
                }))
                .font(crate::ui::semibold(15.0)),
            );
            if !self.selection
                && ui
                    .selectable_label(
                        view.prefs()["activeStylePackId"] == "builtin.raw",
                        view.t("style.modes.raw.name"),
                    )
                    .clicked()
            {
                view.run(
                    "set_active_style_pack",
                    json!({"id":"builtin.raw"}),
                    LOCAL_INVALIDATE,
                );
            }
            let tab_width = ["style.pack.dictationTab", "style.pack.selectionTab"]
                .iter()
                .map(|key| text_width(ui, view.t(key)) + 20.0)
                .sum::<f32>()
                + 10.0;
            ui.allocate_ui_with_layout(
                egui::vec2(tab_width.min(available), 34.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    crate::ui::segments(ui, |ui| {
                        crate::ui::segment_value(
                            ui,
                            &mut self.selection,
                            false,
                            view.t("style.pack.dictationTab"),
                        );
                        crate::ui::segment_value(
                            ui,
                            &mut self.selection,
                            true,
                            view.t("style.pack.selectionTab"),
                        );
                    });
                },
            );
            if ui
                .add(egui::Button::new(view.t("style.pack.marketplaceBtn")).frame(false))
                .clicked()
            {
                view.navigate(crate::Page::Marketplace);
            }
        });
        ui.weak(view.t(if self.selection {
            "style.pack.selectionListDesc"
        } else {
            "style.pack.listDesc"
        }));
        ui.separator();
        let packs = array(view.data(PACKS));
        if packs.is_empty() {
            pending(ui, view, PACKS, "style.pack.summaryCurrentEmpty");
        }
        let selection_id = view.prefs()["selectionPolishStylePackId"]
            .as_str()
            .unwrap_or("builtin.light");
        let mut packs: Vec<_> = packs
            .iter()
            .filter(|pack| text(pack, "id") != "builtin.raw")
            .collect();
        packs.sort_by_key(|pack| match (text(pack, "kind"), text(pack, "id")) {
            ("builtin", "builtin.light") => 1,
            ("builtin", "builtin.structured") => 2,
            ("builtin", "builtin.formal") => 3,
            ("builtin", _) => 0,
            _ => 4,
        });
        let gap = 16.0;
        let columns = if view.prefs()["stackedRowLayout"] == true {
            1
        } else {
            ((available + gap) / (270.0 + gap)).floor().clamp(1.0, 3.0) as usize
        };
        ui.spacing_mut().item_spacing = egui::Vec2::splat(gap);
        for row in 0..(packs.len() + 1).div_ceil(columns) {
            let first = row * columns;
            ui.columns(columns, |panels| {
                self.pack_row(panels, view, &packs[first..], selection_id);
            });
        }
    }

    fn pack_row(
        &mut self,
        panels: &mut [egui::Ui],
        view: &mut crate::View<'_>,
        packs: &[&Value],
        selection_id: &str,
    ) {
        const INSET: i8 = 16;
        const MIN_CONTENT_HEIGHT: f32 = 204.0 - 2.0 * INSET as f32;
        // Leave the frames open while laying out the row. Each band starts below
        // the tallest sibling, including when translations or actions wrap.
        let mut cards = Vec::with_capacity(panels.len());
        let mut tags_y = f32::NEG_INFINITY;
        for (column, &pack) in panels.iter_mut().zip(packs) {
            let active = if self.selection {
                text(pack, "id") == selection_id
            } else {
                flag(pack, "active")
            };
            let fill = match (active, column.visuals().dark_mode) {
                (true, true) => egui::Color32::from_rgb(47, 57, 72),
                (true, false) => column.visuals().selection.bg_fill,
                _ => column.visuals().panel_fill,
            };
            let mut frame = egui::Frame::new()
                .inner_margin(INSET)
                .corner_radius(17)
                .fill(fill)
                .begin(column);
            let ui = &mut frame.content_ui;
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 8.0);
            let start = ui.next_widget_position().y;
            ui.push_id((text(pack, "id"), "heading"), |ui| {
                self.pack_heading(ui, view, pack, active);
            });
            tags_y = tags_y.max(start + 98.0).max(ui.next_widget_position().y);
            cards.push((pack, active, frame));
        }
        let mut actions_y = tags_y;
        for (pack, _, frame) in &mut cards {
            let ui = &mut frame.content_ui;
            ui.add_space((tags_y - ui.next_widget_position().y).max(0.0));
            self.pack_tags(ui, view, pack);
            actions_y = actions_y.max(ui.next_widget_position().y);
        }
        let mut height = MIN_CONTENT_HEIGHT;
        for (pack, active, frame) in &mut cards {
            let ui = &mut frame.content_ui;
            ui.add_space((actions_y - ui.next_widget_position().y).max(0.0));
            ui.push_id((text(pack, "id"), "actions"), |ui| {
                self.pack_actions(ui, view, pack, selection_id, *active);
            });
            height = height.max(ui.min_size().y);
        }
        for (column, (_, _, mut frame)) in panels.iter_mut().zip(cards) {
            // egui 0.37 measures set_min_height from the next widget, after the actions.
            // Equalize the row from the content origin instead.
            let bottom = frame.content_ui.min_rect().top() + height;
            frame.content_ui.expand_to_include_y(bottom);
            frame.end(column);
        }
        if let Some(column) = panels.get_mut(packs.len()) {
            self.add_tile(column, view, height + 2.0 * f32::from(INSET));
        }
    }

    fn add_tile(&mut self, ui: &mut egui::Ui, view: &crate::View<'_>, height: f32) {
        let (rect, button) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), height),
            egui::Sense::click(),
        );
        ui.painter().rect_stroke(
            rect,
            17,
            ui.visuals().window_stroke,
            egui::StrokeKind::Inside,
        );
        crate::ui::hover(ui, &button, false, 17);
        crate::icons::paint(
            ui,
            "plus",
            rect.center() - egui::vec2(0.0, 22.0),
            22.0,
            crate::ui::secondary(ui),
        );
        ui.painter().text(
            rect.center() + egui::vec2(0.0, 12.0),
            egui::Align2::CENTER_CENTER,
            view.t("style.pack.addPackTileTitle"),
            crate::ui::semibold(14.0),
            ui.visuals().text_color(),
        );
        if button.clicked() {
            self.editor = Some(editor::Editor::new(view));
        }
    }

    fn pack_heading(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        pack: &Value,
        active: bool,
    ) {
        let name = pack_name(pack, view);
        ui.horizontal_wrapped(|ui| {
            self.images.pack(ui, view, pack);
            ui.label(RichText::new(&name).font(crate::ui::semibold(14.0)));
            pack_badge(
                ui,
                view.t(if text(pack, "kind") == "builtin" {
                    "style.pack.builtin"
                } else {
                    "style.pack.imported"
                }),
            );
            let origin = text(pack, "originAuthorLogin");
            if !origin.is_empty() && origin != text(view.prefs(), "marketplaceDevLogin") {
                pack_badge(
                    ui,
                    &view
                        .t("style.pack.derivativeBadge")
                        .replace("{{login}}", origin),
                );
            }
            if active {
                crate::icons::icon(ui, "check", 14.0, ui.visuals().hyperlink_color);
                pack_badge(ui, view.t("style.pack.current"));
            }
        });
        let description = presentation::description(pack, view);
        ui.label(
            RichText::new(if description.is_empty() {
                &name
            } else {
                description
            })
            .size(13.0)
            .line_height(Some(19.0))
            .weak(),
        );
    }

    fn pack_tags(&self, ui: &mut egui::Ui, view: &crate::View<'_>, pack: &Value) {
        let mode = if self.selection {
            view.t("style.pack.writtenPolish")
        } else {
            mode_name(pack, view)
        };
        let name = pack_name(pack, view);
        let tag = array(&pack["tags"])
            .iter()
            .filter_map(Value::as_str)
            .map(|tag| presentation::tag(pack, tag, view))
            .find(|tag| !tag.is_empty() && *tag != mode && *tag != name.as_str());
        ui.horizontal_wrapped(|ui| {
            if !mode.is_empty() {
                pack_badge(ui, mode);
            }
            if let Some(tag) = tag {
                pack_badge(ui, tag);
            }
        });
    }

    fn pack_actions(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut crate::View<'_>,
        pack: &Value,
        selection_id: &str,
        active: bool,
    ) {
        let label = view.t(if active {
            "style.pack.current"
        } else if self.selection {
            "style.pack.useForSelection"
        } else {
            "style.pack.activate"
        });
        let command = if self.selection {
            "update_setting_fields"
        } else {
            "set_active_style_pack"
        };
        let imported = text(pack, "kind") != "builtin";
        let width = ui.available_width();
        let label_width = text_width(ui, label) + 20.0;
        let extra = if imported { 32.0 } else { 0.0 };
        let show_labels = label_width
            + text_width(ui, view.t("style.pack.exportShort"))
            + text_width(ui, view.t("style.pack.edit"))
            + 124.0
            + extra
            <= width;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding = egui::vec2(7.0, 4.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            let enabled = !active && flag(pack, "enabled") && !view.busy(command);
            let button = if active {
                egui::Button::new(label)
            } else {
                egui::Button::new(RichText::new(label).color(egui::Color32::WHITE))
                    .fill(egui::Color32::from_rgb(59, 130, 246))
            };
            if ui
                .add_enabled(enabled, button.corner_radius(15).wrap())
                .clicked()
            {
                if self.selection {
                    view.edit("selectionPolishStylePackId", pack["id"].clone());
                } else {
                    view.run(command, json!({"id":pack["id"]}), LOCAL_INVALIDATE);
                }
            }
            let export = "export_style_pack_to_zip";
            if pack_action(
                ui,
                "archive",
                view.t("style.pack.exportShort"),
                show_labels,
                !view.busy(export),
            ) {
                view.run(export, json!({"id":pack["id"]}), &[]);
            }
            if pack_action(
                ui,
                "line-pencil",
                view.t("style.pack.edit"),
                show_labels,
                true,
            ) {
                self.editor = Some(editor::Editor::existing(pack));
            }
            if pack_action(ui, "line-copy", view.t("common.copy"), false, true) {
                self.editor = Some(editor::Editor::duplicate(pack, view));
            }
            if imported
                && pack_action(
                    ui,
                    "line-trash",
                    view.t("style.pack.deleteImported"),
                    false,
                    !view.busy("delete_style_pack"),
                )
            {
                view.confirm(
                    interpolate(
                        view.t("style.pack.deleteLocalScope"),
                        &[("name", &pack_name(pack, view))],
                    ),
                    "delete_style_pack",
                    json!({"id":pack["id"]}),
                    LOCAL_INVALIDATE,
                );
            }
            let can_toggle = !flag(pack, "active")
                && text(pack, "id") != selection_id
                && !view.busy("set_style_pack_enabled");
            let mut enabled = flag(pack, "enabled");
            // Reserve the switch before placing it so a wrapped row cannot widen its column.
            let changed = ui
                .allocate_ui_with_layout(
                    egui::vec2(40.0, 40.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(40.0);
                        ui.add_enabled_ui(can_toggle, |ui| {
                            crate::ui::toggle(ui, "", None, &mut enabled)
                        })
                        .inner
                    },
                )
                .inner;
            if changed {
                view.run(
                    "set_style_pack_enabled",
                    json!({"id":pack["id"],"enabled":enabled}),
                    LOCAL_INVALIDATE,
                );
            }
        });
    }
}

fn mode_name<'a>(pack: &'a Value, view: &'a crate::View<'_>) -> &'a str {
    match text(pack, "baseMode") {
        "raw" => view.t("style.modes.raw.name"),
        "light" => view.t("style.modes.light.name"),
        "structured" => view.t("style.modes.structured.name"),
        "formal" => view.t("style.modes.formal.name"),
        other => other,
    }
}

fn dialog(
    ui: &egui::Ui,
    key: &'static str,
    title: &str,
    width: f32,
    close_label: &str,
    can_close: bool,
    content: impl FnOnce(&mut egui::Ui) -> bool,
) -> bool {
    let modal = egui::Modal::new(egui::Id::unique(key))
        .frame(crate::ui::panel(ui).inner_margin(20))
        .show(ui.ctx(), |ui| {
            let viewport = ui.ctx().content_rect();
            ui.set_width(width.min((viewport.width() - 72.0).max(180.0)));
            ui.spacing_mut().item_spacing = egui::vec2(10.0, 12.0);
            let close = ui
                .horizontal(|ui| {
                    let width = (ui.available_width() - 40.0).max(1.0);
                    ui.add_sized(
                        [width, 30.0],
                        egui::Label::new(RichText::new(title).font(crate::ui::semibold(18.0)))
                            .truncate(),
                    )
                    .on_hover_text(title);
                    crate::ui::icon_button(ui, "close", close_label, 30.0, can_close).clicked()
                })
                .inner;
            let done = egui::ScrollArea::vertical()
                .id_salt("dialog-body")
                .max_height((viewport.height() - 128.0).max(100.0))
                .show(ui, content)
                .inner;
            close || done
        });
    can_close && (modal.inner || modal.should_close())
}

fn text_width(ui: &egui::Ui, text: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(
            text.to_owned(),
            crate::ui::medium(14.0),
            ui.visuals().text_color(),
        )
        .size()
        .x
        .ceil()
}

fn pack_action(
    ui: &mut egui::Ui,
    icon: &str,
    label: &str,
    with_label: bool,
    enabled: bool,
) -> bool {
    if with_label {
        ui.add_enabled(enabled, egui::Button::new(label).frame(false))
            .clicked()
    } else {
        crate::ui::icon_button(ui, icon, label, 28.0, enabled).clicked()
    }
}

fn pack_badge(ui: &mut egui::Ui, label: &str) {
    let font = egui::FontId::proportional(11.0);
    let color = ui.visuals().weak_text_color();
    let size = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), color)
        .size();
    let width = (size.x.ceil() + 16.0).min(ui.available_width());
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, size.y + 8.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, 12, ui.visuals().faint_bg_color);
    if crate::ui::line(ui, rect.shrink2(egui::vec2(7.0, 0.0)), label, font, color) {
        response.on_hover_text(label);
    }
}

fn text<'value>(value: &'value Value, key: &str) -> &'value str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn flag(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn array(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn interpolate(template: &str, values: &[(&str, &str)]) -> String {
    let mut result = template.to_owned();
    for (key, value) in values {
        result = result.replace(&format!("{{{{{key}}}}}"), value);
    }
    result
}

pub(crate) fn pack_name(pack: &Value, view: &crate::View<'_>) -> String {
    let name = text(pack, "name");
    let localized = match (text(pack, "id"), name.trim()) {
        ("builtin.raw", "原文") => Some("style.modes.raw.name"),
        ("builtin.light", "轻度润色") => Some("style.modes.light.name"),
        ("builtin.structured", "清晰结构") => Some("style.modes.structured.name"),
        ("builtin.formal", "正式表达") => Some("style.modes.formal.name"),
        _ => None,
    };
    localized
        .filter(|_| text(pack, "kind") == "builtin")
        .map(|key| view.t(key))
        .unwrap_or(name)
        .to_owned()
}

fn header(ui: &mut egui::Ui, title: &str, description: &str) {
    ui.heading(title);
    ui.weak(description);
    ui.add_space(6.0);
}

fn card(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    crate::ui::panel(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        content(ui);
    });
}

fn badge(ui: &mut egui::Ui, label: &str) {
    ui.label(
        RichText::new(label)
            .small()
            .color(ui.visuals().weak_text_color()),
    );
}

fn action(
    ui: &mut egui::Ui,
    view: &crate::View<'_>,
    command: &str,
    label: &'static str,
    enabled: bool,
) -> bool {
    ui.add_enabled(
        enabled && !view.busy(command),
        egui::Button::new(view.t(label)).wrap(),
    )
    .clicked()
}

fn pending(ui: &mut egui::Ui, view: &crate::View<'_>, key: &str, empty: &'static str) {
    if view.loading(key) {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(view.t("common.loading"));
        });
    } else {
        ui.weak(view.t(empty));
    }
}
