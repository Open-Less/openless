use super::*;

const SAVE: &str = "save_correction_rule";
const LIST: &str = "list_correction_rules";
const TOGGLE: &str = "set_correction_rule_enabled";
const REMOVE: &str = "remove_correction_rule";

#[derive(Default)]
pub(super) struct Draft {
    original: Option<Value>,
    pattern: String,
    replacement: String,
    submitted: Option<u64>,
    focus: bool,
}

fn summary(rule: &Value) -> String {
    format!(
        "{} → {}",
        word(rule),
        rule["replacement"].as_str().unwrap_or_default()
    )
}

impl Draft {
    fn form(&mut self, ui: &mut Ui, view: &mut View<'_>, rules: &[Value]) {
        let editing = self.original.is_some();
        let label = view.t(if editing {
            "vocab.editSave"
        } else {
            "common.add"
        });
        let width = ui.available_width();
        let spacing = ui.spacing().item_spacing.x;
        let button = |text: &str| text_width(ui, text) + 2.0 * ui.spacing().button_padding.x + 3.0;
        let mut actions = button(label);
        if editing {
            actions += spacing + button(view.t("common.cancel"));
        }
        let field_width =
            ((width - actions - 3.0 * spacing - text_width(ui, "→") - 8.0) * 0.5).floor();
        let inline = field_width >= 130.0;
        let field = vec2(if inline { field_width } else { width }, 36.0);
        let mut cancel = false;
        let mut warning = None;
        ui.horizontal_wrapped(|ui| {
            let first = ui.add_sized(
                field,
                TextEdit::singleline(&mut self.pattern)
                    .desired_width(field.x)
                    .hint_text(view.t("vocab.corrections.patternPlaceholder")),
            );
            if std::mem::take(&mut self.focus) {
                first.request_focus();
            }
            if inline {
                ui.weak("→");
            }
            let last = ui.add_sized(
                field,
                TextEdit::singleline(&mut self.replacement)
                    .desired_width(field.x)
                    .hint_text(view.t("vocab.corrections.replacementPlaceholder")),
            );
            let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
            if enter && first.lost_focus() {
                last.request_focus();
            }
            let pattern = self.pattern.trim();
            let replacement = self.replacement.trim();
            let id = self.original.as_ref().and_then(|rule| rule["id"].as_str());
            let valid = match pattern.matches("{num}").count() {
                0 => !replacement.contains("{num}"),
                1 => pattern != "{num}",
                _ => false,
            };
            let duplicate = rules
                .iter()
                .find(|rule| rule["id"].as_str() != id && word(rule).trim() == pattern);
            let stale = self
                .original
                .as_ref()
                .is_some_and(|original| !rules.contains(original));
            if stale {
                warning = Some(view.t("common.operationFailed").to_owned());
            } else if !valid {
                warning = Some(view.t("vocab.corrections.invalid").to_owned());
            } else if let Some(rule) = duplicate {
                let conflict = match view.locale {
                    "zh-CN" => "原词已存在",
                    "zh-TW" => "原詞已存在",
                    _ => "Pattern already exists",
                };
                warning = Some(format!("{conflict} · {}", summary(rule)));
            }
            let changed = self
                .original
                .as_ref()
                .is_none_or(|rule| word(rule) != pattern || rule["replacement"] != replacement);
            let ready = valid && changed && !pattern.is_empty() && !stale && duplicate.is_none();
            let add = egui::Button::new(RichText::new(label).color(egui::Color32::WHITE))
                .fill(crate::ui::primary_fill(ui))
                .corner_radius(15);
            if (ui.add_enabled(ready, add).clicked() || (enter && last.lost_focus()))
                && ready
                && ui.is_enabled()
            {
                self.submitted = Some(view.success(SAVE));
                let args =
                    json!({"id":id,"pattern":pattern,"replacement":replacement,"enabled":null});
                view.run(SAVE, args, RULES);
            }
            cancel = editing && ui.button(view.t("common.cancel")).clicked();
        });
        if let Some(message) = warning {
            ui.colored_label(ui.visuals().error_fg_color, message);
        }
        if cancel {
            *self = Self::default();
        }
    }
}

impl Vocabulary {
    pub(super) fn corrections(&mut self, ui: &mut Ui, view: &mut View<'_>) {
        view.read(LIST);
        ui.heading(view.t("vocab.corrections.title"));
        ui.weak(view.t("vocab.corrections.tip"));
        if let Some(removal) = &mut self.removal {
            if removal.show(ui, view) {
                self.removal = None;
            }
        }
        if self
            .rule
            .submitted
            .is_some_and(|before| view.success(SAVE) > before)
        {
            self.rule = Default::default();
        }
        let Some(rules) = view.data(LIST).as_array() else {
            if view.loading(LIST) {
                ui.spinner();
            } else if ui.button(view.t("common.retry")).clicked() {
                view.actions.invalidate.push(LIST);
            }
            return;
        };
        let available = !view.loading(LIST)
            && ![SAVE, TOGGLE, REMOVE].iter().any(|cmd| view.busy(cmd))
            && self.removal.is_none();
        ui.add_space(16.0);
        design::panel(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add_enabled_ui(available, |ui| self.rule.form(ui, view, rules));
            if rules.is_empty() {
                ui.add_space(6.0);
                egui::Frame::new()
                    .fill(ui.visuals().faint_bg_color.gamma_multiply(0.65))
                    .stroke(egui::Stroke::new(0.6, ui.visuals().window_stroke.color))
                    .corner_radius(15)
                    .inner_margin(egui::Margin::symmetric(14, 12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            design::icon_tile(ui, "chevLR", true);
                            let title = view.t("emptyStates.firstUse.correctionsTitle");
                            let add = view.t("emptyStates.firstUse.correctionsAdd");
                            ui.label(RichText::new(title).font(design::medium(13.5)));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(add)
                                                    .font(design::medium(13.0))
                                                    .color(design::secondary(ui)),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        self.rule.focus = true;
                                        ui.ctx().request_repaint();
                                    }
                                },
                            );
                        });
                    });
            }
        });
        if rules.is_empty() {
            return;
        }
        let learned = rules.iter().filter(|rule| rule["source"] == "learned");
        let count = learned.clone().count();
        ui.horizontal_wrapped(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.search).hint_text(view.t("vocab.searchPlaceholder")),
            );
            ui.selectable_value(&mut self.filter, 0, view.t("vocab.filter.all"));
            ui.selectable_value(
                &mut self.filter,
                4,
                view.t("vocab.corrections.onlyLearned")
                    .replace("{{count}}", &count.to_string()),
            );
            if ui
                .add_enabled(
                    available && count > 0 && self.rule.original.is_none(),
                    egui::Button::new(view.t("vocab.corrections.removeAllLearned")),
                )
                .clicked()
            {
                let target = view
                    .t("vocab.corrections.deleteLearnedTarget")
                    .replace("{{count}}", &count.to_string());
                let ids = learned.map(|rule| batch::key(rule).to_owned()).collect();
                self.removal = Some(batch::Removal::new(
                    view.t("vocab.corrections.deleteScope")
                        .replace("{{target}}", &target),
                    ids,
                    true,
                ));
            }
            if ui.button(view.t("common.refresh")).clicked() {
                view.actions.invalidate.push(LIST);
            }
        });
        self.update_filter(view.revision(LIST), self.filter, rules);
        if self.visible.is_empty() {
            ui.weak(view.t("vocab.searchEmpty"));
        }
        ui.add_enabled_ui(available && self.rule.original.is_none(), |ui| {
            ScrollArea::vertical().show_rows(ui, 38.0, self.visible.len(), |ui, range| {
                for position in range {
                    let rule = &rules[self.visible[position]];
                    let target = summary(rule);
                    ui.horizontal(|ui| {
                        ui.set_height(38.0);
                        let mut enabled = rule["enabled"].as_bool().unwrap_or(true);
                        let hint = view.t(if enabled {
                            "vocab.corrections.tipDisabled"
                        } else {
                            "vocab.corrections.tipEnabled"
                        });
                        if ui
                            .add(egui::Checkbox::without_text(&mut enabled))
                            .on_hover_text(hint)
                            .changed()
                        {
                            view.run(TOGGLE, json!({"id":rule["id"],"enabled":enabled}), RULES);
                        }
                        if rule["source"] == "learned" {
                            ui.weak(view.t("vocab.corrections.learnedBadge"))
                                .on_hover_text(view.t("vocab.corrections.learnedTip"));
                        }
                        ui.add_sized(
                            [(ui.available_width() - 82.0).max(24.0), 32.0],
                            egui::Label::new(target.as_str()).truncate(),
                        )
                        .on_hover_text(&target);
                        if design::icon_button(ui, "line-pencil", view.t("vocab.edit"), 30.0, true)
                            .clicked()
                        {
                            self.rule = Draft {
                                original: Some(rule.clone()),
                                pattern: word(rule).into(),
                                replacement: rule["replacement"]
                                    .as_str()
                                    .unwrap_or_default()
                                    .into(),
                                submitted: None,
                                focus: true,
                            };
                        }
                        if design::icon_button(
                            ui,
                            "line-trash",
                            view.t("vocab.corrections.removeAria"),
                            30.0,
                            true,
                        )
                        .clicked()
                        {
                            view.confirm(
                                view.t("vocab.corrections.deleteScope")
                                    .replace("{{target}}", &target),
                                REMOVE,
                                json!({"id":rule["id"]}),
                                RULES,
                            );
                        }
                    });
                }
            });
        });
    }
}
