use crate::{icons, settings::Settings, ui as design, View};
use egui::{Align, Layout, RichText, ScrollArea, Ui};
use serde_json::{json, Value};

const PROGRESS: &str = "get_desktop_onboarding_state";
const SAVE_PROGRESS: &str = "save_desktop_guide_progress";
const FINISH: &str = "set_desktop_onboarding_finished";

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Step {
    #[default]
    Loading,
    Welcome,
    Microphone,
    Accessibility,
    Pipeline,
    Services,
    Writing,
    Shortcut,
    Tutorial,
    Advanced,
    Materials,
    Finish,
    Done,
}

const STEPS: [(Step, &str); 11] = [
    (Step::Welcome, "welcome"),
    (Step::Microphone, "microphone"),
    (Step::Accessibility, "accessibility"),
    (Step::Pipeline, "mode"),
    (Step::Services, "recognition"),
    (Step::Writing, "polish"),
    (Step::Shortcut, "shortcut"),
    (Step::Tutorial, "tutorialShortcut"),
    (Step::Advanced, "tutorialAdvanced"),
    (Step::Materials, "tutorialMaterials"),
    (Step::Finish, "finish"),
];

impl Step {
    fn key(self) -> &'static str {
        STEPS
            .iter()
            .find(|entry| entry.0 == self)
            .map_or("welcome", |entry| entry.1)
    }
}

#[derive(Default)]
pub(crate) struct Guide {
    step: Step,
    answers: std::collections::BTreeMap<String, String>,
    finishing: Option<u64>,
    poll_at: Option<std::time::Instant>,
    polls: u8,
    focused: bool,
    name: String,
    preview_started: Option<f64>,
    logo: Option<egui::TextureHandle>,
}

fn shortcut(binding: &Value) -> String {
    binding["modifiers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .chain(binding["primary"].as_str())
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join(" + ")
}

pub(crate) fn configured(status: &Value) -> bool {
    if status["pipelineMode"] == "multimodal" {
        status["omniConfigured"] == true
    } else {
        status["asrConfigured"]
            .as_bool()
            .unwrap_or(status["volcengineConfigured"] == true)
            && status["llmConfigured"]
                .as_bool()
                .unwrap_or(status["arkConfigured"] == true)
    }
}

impl Guide {
    pub(crate) fn finished(&self) -> bool {
        self.step == Step::Done
    }

    pub(crate) fn reopen(&mut self) {
        *self = Self {
            step: Step::Welcome,
            ..Self::default()
        };
    }

    fn progress(&self, finished: bool) -> Value {
        json!({"version":1, "step":self.step.key(), "name":self.name.trim(), "answers":self.answers, "finished":finished})
    }

    pub(crate) fn active(&mut self, view: &mut View<'_>) -> bool {
        if self
            .finishing
            .is_some_and(|count| view.success(FINISH) > count)
        {
            self.finishing = None;
            self.step = Step::Done;
        }
        if self.step == Step::Loading {
            view.read(PROGRESS);
            view.read("get_platform_capabilities");
            view.read("get_credentials");
            if !cfg!(windows) {
                view.read("check_accessibility_permission");
                view.read("check_microphone_permission");
            } else {
                view.read("get_hotkey_status");
            }
            if [
                PROGRESS,
                "get_settings_snapshot",
                "get_platform_capabilities",
                "get_credentials",
                "check_accessibility_permission",
                "check_microphone_permission",
                "get_hotkey_status",
            ]
            .iter()
            .any(|key| view.loading(key))
            {
                return true;
            }
            let finished = view.data(PROGRESS)["finished"] == true;
            let progress = &view.data(PROGRESS)["progress"];
            if !finished
                && progress["version"] == 1
                && progress["finished"] == false
                && (progress["step"] != "welcome"
                    || progress["name"]
                        .as_str()
                        .is_some_and(|name| !name.is_empty())
                    || progress["answers"]
                        .as_object()
                        .is_some_and(|answers| !answers.is_empty()))
            {
                self.name = progress["name"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .take(40)
                    .collect();
                self.answers = STEPS
                    .iter()
                    .filter_map(|(_, id)| {
                        let answer = progress["answers"][*id].as_str()?;
                        matches!(answer, "done" | "later")
                            .then(|| ((*id).to_owned(), answer.to_owned()))
                    })
                    .collect();
                self.step = STEPS
                    .iter()
                    .find(|entry| progress["step"] == entry.1)
                    .map_or(
                        if progress["step"] == "features" {
                            Step::Tutorial
                        } else {
                            Step::Welcome
                        },
                        |entry| entry.0,
                    );
                return true;
            }
            if cfg!(windows)
                && (finished || configured(view.data("get_credentials")))
                && view.data("get_hotkey_status")["state"] == "starting"
                && self.polls < 20
            {
                let now = std::time::Instant::now();
                if self.poll_at.is_none_or(|deadline| now >= deadline) {
                    self.polls += 1;
                    self.poll_at = Some(now + std::time::Duration::from_millis(150));
                    view.actions.invalidate.push("get_hotkey_status");
                }
                return true;
            }
            let microphone = view.data("check_microphone_permission").as_str();
            self.step = if !finished && !configured(view.data("get_credentials")) {
                Step::Welcome
            } else if cfg!(windows) && view.data("get_hotkey_status")["state"] == "failed" {
                Step::Shortcut
            } else if cfg!(target_os = "macos")
                && !matches!(
                    view.data("check_accessibility_permission").as_str(),
                    Some("granted" | "notApplicable")
                )
            {
                Step::Accessibility
            } else if !cfg!(windows)
                && (matches!(microphone, Some("denied" | "restricted"))
                    || (!finished && microphone == Some("notDetermined")))
            {
                Step::Microphone
            } else {
                Step::Done
            };
        }
        self.step != Step::Done
    }

    pub(crate) fn show(&mut self, ui: &mut Ui, view: &mut View<'_>, settings: &mut Settings) {
        if self.step == Step::Loading {
            if self.poll_at.is_some() {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(150));
            }
            ui.centered_and_justified(|ui| {
                ui.spinner();
            });
            return;
        }
        let mode = crate::services::pipeline(view.prefs());
        let multimodal = mode == "multimodal";
        let focused = ui.input(|input| input.focused);
        if focused && !self.focused {
            view.actions.invalidate.extend([
                "check_microphone_permission",
                "check_accessibility_permission",
                "get_credentials",
            ]);
        }
        self.focused = focused;
        view.read("get_credentials");
        let steps = STEPS.map(|entry| entry.0);
        let visible = |step: &Step| match step {
            Step::Accessibility => cfg!(target_os = "macos"),
            Step::Writing => !multimodal,
            Step::Shortcut => {
                view.data("get_platform_capabilities")["supportsDesktopHotkey"] != false
            }
            _ => true,
        };
        let steps = steps.into_iter().filter(visible).collect::<Vec<_>>();
        if !steps.contains(&self.step) {
            self.step = Step::Services;
        }
        let step = self.step;
        let tutorial = matches!(step, Step::Tutorial | Step::Advanced | Step::Materials);
        let blocked = |view: &View<'_>, settings: &Settings| {
            settings.services.pending()
                || settings.capturing()
                || view.busy(FINISH)
                || view.busy(SAVE_PROGRESS)
                || view.busy("update_setting_fields")
                || view.busy("set_dictation_hotkey")
                || view.busy("set_credential")
                || view.busy("create_channel")
                || view.busy("set_channel_enabled")
                || view.busy("set_channel_provider_type")
                || view.busy("set_active_omni_provider")
                || view.busy("set_active_asr_provider")
                || view.busy("set_active_llm_provider")
        };
        let index = steps
            .iter()
            .position(|candidate| *candidate == step)
            .unwrap_or(0);
        let mut finish = None;
        ui.horizontal(|ui| {
            if self.logo.is_none() {
                if let Ok(image) =
                    eframe::icon_data::from_png_bytes(include_bytes!("../../../public/AppIcon.png"))
                {
                    self.logo = Some(ui.ctx().load_texture(
                        "guide-icon",
                        egui::ColorImage::from_rgba_unmultiplied(
                            [image.width as usize, image.height as usize],
                            &image.rgba,
                        ),
                        egui::TextureOptions::LINEAR,
                    ));
                }
            }
            if let Some(logo) = &self.logo {
                ui.add(egui::Image::from_texture(logo).fit_to_exact_size(egui::Vec2::splat(28.0)));
            }
            ui.label(RichText::new("OpenLess").font(design::semibold(17.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !blocked(view, settings),
                        egui::Button::new(view.t("desktopGuide.skipAll")).frame(false),
                    )
                    .clicked()
                {
                    finish = Some(true);
                }
            });
        });
        let (title, body) = match step {
            Step::Welcome => ("desktopGuide.title", "desktopGuide.intro"),
            Step::Microphone => (
                "desktopGuide.microphoneTitle",
                "desktopGuide.microphoneBody",
            ),
            Step::Accessibility => (
                "desktopGuide.accessibilityTitle",
                "desktopGuide.accessibilityBody",
            ),
            Step::Pipeline => ("desktopGuide.modeTitle", "desktopGuide.modeBody"),
            Step::Services if multimodal => ("desktopGuide.omniTitle", "desktopGuide.omniBody"),
            Step::Services => (
                "desktopGuide.recognitionTitle",
                "desktopGuide.recognitionBody",
            ),
            Step::Writing => ("desktopGuide.polishTitle", "desktopGuide.polishBody"),
            Step::Shortcut => ("desktopGuide.shortcutTitle", "desktopGuide.shortcutBody"),
            Step::Tutorial => (
                "desktopGuide.tutorialShortcutTitle",
                "desktopGuide.tutorialShortcutBody",
            ),
            Step::Advanced => (
                "desktopGuide.tutorialAdvancedTitle",
                "desktopGuide.tutorialAdvancedAutoStyle",
            ),
            Step::Materials => (
                "desktopGuide.tutorialMaterialsTitle",
                "desktopGuide.tutorialMaterialsBody",
            ),
            Step::Finish => (
                "desktopGuide.finishTitle",
                if self.answers.values().any(|answer| answer == "later") {
                    "desktopGuide.finishPending"
                } else {
                    "desktopGuide.finishBody"
                },
            ),
            Step::Loading | Step::Done => return,
        };
        let key = shortcut(&view.prefs()["dictationHotkey"]);
        let name = if self.name.trim().is_empty() {
            String::new()
        } else {
            format!(" {}", self.name.trim())
        };
        let heading = view
            .t(title)
            .replace("{{name}}", &name)
            .replace("{{key}}", &key);
        let width = if tutorial { 960.0 } else { 600.0 };
        let bounds = ui.available_rect_before_wrap();
        let height = (bounds.height() - 80.0).clamp(
            128.0,
            if matches!(step, Step::Services | Step::Writing | Step::Shortcut) {
                540.0
            } else {
                370.0
            },
        );
        let area = egui::Rect::from_center_size(
            bounds.center(),
            egui::vec2(bounds.width().min(width), height + 64.0),
        );
        let mut stage = design::child(ui, area, "onboarding-stage");
        let ui = &mut stage;
        ScrollArea::vertical()
            .id_salt(("onboarding", index))
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    let copy = view.t(body).replace("{{path}}", view.t("appStyles.title"));
                    if tutorial && ui.available_width() > 740.0 {
                        ui.columns(2, |panels| {
                            panels[0].add_space(40.0);
                            self.lesson(&mut panels[0], view, &heading, &copy, &key);
                            self.preview(&mut panels[1], view, &key);
                        });
                        return;
                    }
                    if tutorial {
                        self.lesson(ui, view, &heading, &copy, &key);
                        self.preview(ui, view, &key);
                        return;
                    }
                    ui.add_space(12.0);
                    ui.label(RichText::new(heading).font(design::semibold(28.0)));
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(copy)
                            .line_height(Some(25.0))
                            .color(design::secondary(ui)),
                    );
                    ui.add_space(20.0);
                    ui.with_layout(Layout::top_down(Align::Min), |ui| match step {
                        Step::Welcome => {
                            ui.label(view.t("desktopGuide.welcomeBody"));
                            ui.add_space(12.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut self.name)
                                    .char_limit(40)
                                    .min_size(egui::vec2(0.0, 42.0))
                                    .vertical_align(Align::Center)
                                    .desired_width(f32::INFINITY)
                                    .hint_text(view.t("desktopGuide.name")),
                            );
                            settings.interface(ui, view);
                        }
                        Step::Microphone => Settings::permission(
                            ui,
                            view,
                            "onboarding.micTitle",
                            "check_microphone_permission",
                            "request_microphone_permission",
                            "microphone",
                        ),
                        Step::Accessibility => Settings::permission(
                            ui,
                            view,
                            "onboarding.accessibilityTitle",
                            "check_accessibility_permission",
                            "request_accessibility_permission",
                            "accessibility",
                        ),
                        Step::Pipeline => {
                            for (mode, title, hint) in [
                                (
                                    "traditional",
                                    "desktopGuide.traditional",
                                    "desktopGuide.traditionalHint",
                                ),
                                (
                                    "multimodal",
                                    "desktopGuide.multimodal",
                                    "desktopGuide.multimodalHint",
                                ),
                            ] {
                                let active = crate::services::pipeline(view.prefs()) == mode;
                                design::panel(ui).show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    if ui
                                        .add_enabled(
                                            !view.busy("update_setting_fields"),
                                            egui::Button::new(view.t(title)).selected(active),
                                        )
                                        .clicked()
                                    {
                                        crate::services::activate(view, mode);
                                    }
                                    ui.weak(view.t(hint));
                                });
                            }
                        }
                        Step::Services => {
                            settings
                                .services
                                .setup(ui, view, if multimodal { 2 } else { 0 })
                        }
                        Step::Writing => settings.services.setup(ui, view, 1),
                        Step::Shortcut => {
                            settings.dictation_shortcut(ui, view);
                            ui.weak(view.t("desktopGuide.shortcutHint"));
                        }
                        Step::Finish => {
                            for (item, title) in [
                                (Step::Microphone, "desktopGuide.microphoneTitle"),
                                (Step::Accessibility, "desktopGuide.accessibilityTitle"),
                                (
                                    Step::Services,
                                    if multimodal {
                                        "desktopGuide.omniTitle"
                                    } else {
                                        "desktopGuide.recognitionTitle"
                                    },
                                ),
                                (Step::Writing, "desktopGuide.polishTitle"),
                                (Step::Shortcut, "desktopGuide.shortcutTitle"),
                            ] {
                                if steps.contains(&item) {
                                    let done = self
                                        .answers
                                        .get(item.key())
                                        .is_some_and(|answer| answer == "done");
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(view.t(title));
                                        ui.strong(view.t(if done {
                                            "desktopGuide.allSet"
                                        } else {
                                            "desktopGuide.deferred"
                                        }));
                                    });
                                }
                            }
                        }
                        _ => {}
                    });
                });
            });
        ui.horizontal_wrapped(|ui| {
            if let Some(previous) = steps[..index].last().copied() {
                if ui
                    .add_enabled(
                        !blocked(view, settings),
                        egui::Button::new(view.t("desktopGuide.back")),
                    )
                    .clicked()
                {
                    self.step = previous;
                }
            }
            let ready = match step {
                Step::Microphone => matches!(
                    view.data("check_microphone_permission").as_str(),
                    Some("granted" | "notApplicable")
                ),
                Step::Accessibility => matches!(
                    view.data("check_accessibility_permission").as_str(),
                    Some("granted" | "notApplicable")
                ),
                Step::Services if multimodal => {
                    view.data("get_credentials")["omniConfigured"] == true
                }
                Step::Services => view.data("get_credentials")["asrConfigured"] == true,
                Step::Writing => view.data("get_credentials")["llmConfigured"] == true,
                Step::Shortcut => !view.prefs()["dictationHotkey"]["primary"]
                    .as_str()
                    .unwrap_or_default()
                    .is_empty(),
                _ => true,
            };
            let next_label = match step {
                Step::Welcome => "desktopGuide.start",
                Step::Finish => "desktopGuide.enter",
                Step::Shortcut if ready => "desktopGuide.keepShortcut",
                _ if !ready => "desktopGuide.later",
                _ => "desktopGuide.next",
            };
            let busy = blocked(view, settings)
                || (step == Step::Microphone
                    && (view.loading("check_microphone_permission")
                        || view.busy("request_microphone_permission")))
                || (step == Step::Accessibility
                    && (view.loading("check_accessibility_permission")
                        || view.busy("request_accessibility_permission")))
                || (step == Step::Pipeline && (mode == "deepseek" || !view.prefs().is_object()))
                || (matches!(step, Step::Writing | Step::Services)
                    && view.loading("get_credentials"))
                || (step == Step::Shortcut && view.loading("get_settings_snapshot"));
            let next = ui
                .with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let ink = if ui.visuals().dark_mode {
                        egui::Color32::BLACK
                    } else {
                        egui::Color32::WHITE
                    };
                    ui.add_enabled(
                        !busy,
                        egui::Button::new(
                            RichText::new(view.t(next_label))
                                .font(design::semibold(14.0))
                                .color(ink),
                        )
                        .fill(ui.visuals().text_color())
                        .min_size(egui::vec2(150.0, 42.0))
                        .corner_radius(21),
                    )
                    .clicked()
                })
                .inner;
            if next {
                if step == Step::Pipeline && multimodal {
                    self.answers.remove("polish");
                }
                if step != Step::Finish {
                    self.answers.insert(
                        step.key().to_owned(),
                        if ready { "done" } else { "later" }.into(),
                    );
                }
                if let Some(next) = steps.get(index + 1).copied() {
                    self.step = next;
                } else {
                    finish = Some(false);
                }
            }
        });
        if self.step != step && view.data(PROGRESS).get("progress").is_some() {
            view.run(
                SAVE_PROGRESS,
                json!({"progress": self.progress(false)}),
                &[],
            );
        }
        if let Some(skipped) = finish {
            self.finishing = Some(view.success(FINISH));
            view.run(
                FINISH,
                json!({"finished":!skipped, "skipped":skipped, "progress":self.progress(!skipped), "markTutorial": !skipped || tutorial || step == Step::Finish}),
                &[PROGRESS],
            );
        }
        if self.step != step || finish.is_some() {
            settings.close();
            self.preview_started = None;
            match self.step {
                Step::Services => {
                    view.actions.invalidate.push("get_credentials");
                    settings.services.select(if multimodal { 2 } else { 0 });
                }
                Step::Writing => settings.services.select(1),
                _ => {}
            }
            if finish.is_some() {
                self.logo = None;
            }
            ui.ctx().request_repaint();
        }
    }

    fn lesson(
        &self,
        ui: &mut Ui,
        view: &View<'_>,
        heading: &str,
        body: &str,
        shortcut_label: &str,
    ) {
        ui.label(RichText::new(heading).font(design::semibold(24.0)));
        ui.add_space(16.0);
        let selection = shortcut(&view.prefs()["selectionPolishHotkey"]);
        let points = match self.step {
            Step::Advanced => vec![
                (
                    "pencil",
                    if selection.is_empty() {
                        String::new()
                    } else {
                        view.t("desktopGuide.tutorialAdvancedSelection")
                            .replace("{{key}}", &selection)
                    },
                ),
                ("sparkle", body.to_owned()),
            ],
            Step::Materials => vec![
                ("copy", body.to_owned()),
                (
                    "paperclip",
                    view.t("desktopGuide.tutorialMaterialsContinuous")
                        .replace("{{key}}", shortcut_label),
                ),
            ],
            _ => vec![
                ("keyboard", shortcut_label.to_owned()),
                ("sparkle", body.to_owned()),
            ],
        };
        for (icon, text) in points.into_iter().filter(|(_, text)| !text.is_empty()) {
            ui.horizontal_top(|ui| {
                icons::icon(ui, icon, 17.0, ui.visuals().weak_text_color());
                ui.label(RichText::new(text).size(14.0).line_height(Some(23.0)));
            });
        }
    }

    fn preview(&mut self, ui: &mut Ui, view: &View<'_>, shortcut_label: &str) {
        let now = ui.ctx().time();
        let started = *self.preview_started.get_or_insert(now);
        let elapsed = if ui.style().animation_time == 0.0 {
            4.0
        } else {
            (now - started) as f32
        };
        let (rect, play) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), 220.0),
            egui::Sense::click(),
        );
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 20, ui.visuals().window_fill());
        let ink = ui.visuals().text_color();
        let accent = ui.visuals().hyperlink_color;
        let center = rect.center();
        let caption = match self.step {
            Step::Advanced => view.t("appStyles.title"),
            Step::Materials => view.t("history.copiedContent"),
            _ => view.t("desktopGuide.tutorialShortcutBody"),
        };
        let fraction = ((elapsed - 0.6) / 2.2).clamp(0.0, 1.0);
        let length = (caption.chars().count() as f32 * fraction).round() as usize;
        let text: String = caption.chars().take(length).collect();
        let sheet = rect.shrink2(egui::vec2(24.0, 22.0));
        painter.rect_filled(sheet, 14, ui.visuals().panel_fill);
        let position = sheet.left_top() + egui::vec2(14.0, 16.0);
        let galley = painter.layout(text, design::medium(14.0), ink, sheet.width() - 28.0);
        painter.galley(position, galley, ink);
        let key =
            egui::Rect::from_center_size(center + egui::vec2(0.0, 48.0), egui::vec2(142.0, 34.0));
        painter.rect_filled(key, 17, ui.visuals().faint_bg_color);
        if elapsed < 3.1 {
            for index in 0..17 {
                let height = 2.0 + 8.0 * ((elapsed * 7.0 + index as f32 * 0.9).sin()).abs();
                let point = key.center() + egui::vec2((index as f32 - 8.0) * 6.0, 0.0);
                painter.vline(
                    point.x,
                    point.y - height..=point.y + height,
                    egui::Stroke::new(2.4, accent),
                );
            }
            ui.ctx().request_repaint_after_secs(1.0 / 30.0);
        } else {
            design::line(
                ui,
                key.shrink2(egui::vec2(20.0, 0.0)),
                shortcut_label,
                design::medium(13.0),
                ink,
            );
            icons::paint(
                ui,
                "refresh",
                key.right_center() - egui::vec2(16.0, 0.0),
                14.0,
                accent,
            );
        }
        if play.clicked() {
            self.preview_started = Some(now);
            ui.ctx().request_repaint();
        }
    }
}
