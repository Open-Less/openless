use egui::{self, RichText};
use serde_json::{json, Value};

mod editor;
mod marketplace;
pub(crate) use marketplace::Login;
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
    editor: Option<editor::Editor>,
    import_open: bool,
    import_path: String,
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
        header(ui, view.t("style.pack.title"), view.t("style.pack.desc"));
        if let Some(editor) = &mut self.editor {
            if editor.show(ui, view, self.selection) {
                self.editor = None;
            }
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(
                &mut self.selection,
                false,
                view.t("style.pack.dictationTab"),
            );
            ui.selectable_value(&mut self.selection, true, view.t("style.pack.selectionTab"));
            if ui.button(view.t("style.pack.addPackTileTitle")).clicked() {
                self.editor = Some(editor::Editor::new(view));
            }
            if ui.button(view.t("style.pack.importZip")).clicked() {
                self.import_open = !self.import_open;
            }
        });
        if self.import_open {
            card(ui, |ui| {
                ui.label(view.t("style.pack.importZip"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.import_path)
                        .hint_text("/…/style.zip")
                        .desired_width(f32::INFINITY),
                );
                if action(
                    ui,
                    view,
                    "import_style_pack_from_zip",
                    "style.pack.importZip",
                    !self.import_path.trim().is_empty(),
                ) {
                    view.run(
                        "import_style_pack_from_zip",
                        json!({"zipPath":self.import_path.trim()}),
                        LOCAL_INVALIDATE,
                    );
                }
            });
        }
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
        for pack in packs {
            if self.selection && text(pack, "id") == "builtin.raw" {
                continue;
            }
            ui.push_id(text(pack, "id"), |ui| {
                card(ui, |ui| {
                    let active = if self.selection {
                        text(pack, "id") == selection_id
                    } else {
                        flag(pack, "active")
                    };
                    ui.horizontal_wrapped(|ui| {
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
                    ui.label(presentation::description(pack, view));
                    ui.horizontal_wrapped(|ui| {
                        for tag in array(&pack["tags"]) {
                            badge(
                                ui,
                                presentation::tag(pack, tag.as_str().unwrap_or_default(), view),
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
                            if self.selection {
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
                        if ui.button(view.t("style.pack.edit")).clicked() {
                            self.editor = Some(editor::Editor::existing(pack));
                        }
                        let mut enabled = flag(pack, "enabled");
                        if ui
                            .add_enabled(
                                !view.busy("set_style_pack_enabled"),
                                egui::Checkbox::without_text(&mut enabled),
                            )
                            .on_hover_text(view.t("style.masterToggle"))
                            .changed()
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
    egui::Frame::group(ui.style())
        .inner_margin(14.0)
        .show(ui, |ui| {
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
