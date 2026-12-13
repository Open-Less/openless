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
                if action(
                    ui,
                    view,
                    "import_style_pack_from_zip",
                    "style.pack.importZip",
                    self.editor.is_none(),
                ) {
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
        ui.horizontal_wrapped(|ui| {
            if ui.button(view.t("style.pack.marketplaceBtn")).clicked() {
                view.navigate(crate::Page::Marketplace);
            }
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
            crate::ui::segments(ui, |ui| {
                ui.selectable_value(
                    &mut self.selection,
                    false,
                    view.t("style.pack.dictationTab"),
                );
                ui.selectable_value(&mut self.selection, true, view.t("style.pack.selectionTab"));
            });
        });
        ui.weak(view.t(if self.selection {
            "style.pack.selectionListDesc"
        } else {
            "style.pack.listDesc"
        }));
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
        let columns = if view.prefs()["stackedRowLayout"] == true || ui.available_width() < 550.0 {
            1
        } else if ui.available_width() < 790.0 {
            2
        } else {
            3
        };
        ui.spacing_mut().item_spacing = egui::vec2(16.0, 16.0);
        for row in 0..(packs.len() + 1).div_ceil(columns) {
            ui.columns(columns, |panels| {
                for (column, ui) in panels.iter_mut().enumerate() {
                    let index = row * columns + column;
                    if index == packs.len() {
                        let (rect, button) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 204.0),
                            egui::Sense::click(),
                        );
                        ui.painter().rect_stroke(
                            rect,
                            23,
                            ui.visuals().window_stroke,
                            egui::StrokeKind::Inside,
                        );
                        crate::ui::hover(ui, &button, false, 23);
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
                        continue;
                    }
                    let Some(&pack) = packs.get(index) else {
                        continue;
                    };
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 8.0);
                    ui.push_id(text(pack, "id"), |ui| {
                        card(ui, |ui| {
                            ui.set_min_height(172.0);
                            let start = ui.next_widget_position().y;
                            let active = if self.selection {
                                text(pack, "id") == selection_id
                            } else {
                                flag(pack, "active")
                            };
                            ui.horizontal_wrapped(|ui| {
                                self.images.pack(ui, view, pack);
                                ui.label(RichText::new(pack_name(pack, view)).strong().size(16.0));
                                badge(
                                    ui,
                                    view.t(if text(pack, "kind") == "builtin" {
                                        "style.pack.builtin"
                                    } else {
                                        "style.pack.imported"
                                    }),
                                );
                                if active {
                                    badge(ui, view.t("style.pack.active"));
                                }
                            });
                            ui.label(
                                RichText::new(presentation::description(pack, view))
                                    .size(13.0)
                                    .line_height(Some(19.0))
                                    .weak(),
                            );
                            ui.add_space((start + 106.0 - ui.next_widget_position().y).max(0.0));
                            ui.horizontal_wrapped(|ui| {
                                for tag in array(&pack["tags"]) {
                                    badge(
                                        ui,
                                        presentation::tag(
                                            pack,
                                            tag.as_str().unwrap_or_default(),
                                            view,
                                        ),
                                    );
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                if action(
                                    ui,
                                    view,
                                    if self.selection {
                                        "update_setting_fields"
                                    } else {
                                        "set_active_style_pack"
                                    },
                                    if active {
                                        "style.pack.current"
                                    } else if self.selection {
                                        "style.pack.useForSelection"
                                    } else {
                                        "style.pack.activate"
                                    },
                                    !active && flag(pack, "enabled"),
                                ) {
                                    if self.selection {
                                        view.edit("selectionPolishStylePackId", pack["id"].clone());
                                    } else {
                                        view.run(
                                            "set_active_style_pack",
                                            json!({"id":pack["id"]}),
                                            LOCAL_INVALIDATE,
                                        );
                                    }
                                }
                                if action(
                                    ui,
                                    view,
                                    "export_style_pack_to_zip",
                                    "style.pack.exportShort",
                                    true,
                                ) {
                                    view.run(
                                        "export_style_pack_to_zip",
                                        json!({"id":pack["id"]}),
                                        &[],
                                    );
                                }
                                if ui.button(view.t("style.pack.edit")).clicked() {
                                    self.editor = Some(editor::Editor::existing(pack));
                                }
                                if ui.button(view.t("common.copy")).clicked() {
                                    self.editor = Some(editor::Editor::duplicate(pack, view));
                                }
                                let mut enabled = flag(pack, "enabled");
                                if ui
                                    .add_enabled_ui(
                                        !flag(pack, "active")
                                            && text(pack, "id") != selection_id
                                            && !view.busy("set_style_pack_enabled"),
                                        |ui| {
                                            ui.set_max_width(48.0);
                                            crate::ui::toggle(ui, "", None, &mut enabled)
                                        },
                                    )
                                    .inner
                                {
                                    view.run(
                                        "set_style_pack_enabled",
                                        json!({"id":pack["id"],"enabled":enabled}),
                                        LOCAL_INVALIDATE,
                                    );
                                }
                                if text(pack, "kind") != "builtin"
                                    && action(
                                        ui,
                                        view,
                                        "delete_style_pack",
                                        "style.pack.deleteImported",
                                        true,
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
                            });
                        });
                    });
                }
            });
        }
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
