mod controls;
mod video;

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
    requesting: Option<u64>,
    checking: Option<u64>,
    config_required: bool,
    editing: bool,
    content_height: f32,
    name: String,
    video: video::Player,
    welcome: crate::cloud::Welcome,
    logo: Option<egui::TextureHandle>,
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
        // Warm one lesson ahead without holding up controls or loading decoders off-screen.
        match step {
            Step::Microphone
            | Step::Accessibility
            | Step::Pipeline
            | Step::Services
            | Step::Writing
            | Step::Shortcut => {
                video::preload(view, Step::Tutorial.key());
            }
            Step::Tutorial => video::preload(view, Step::Advanced.key()),
            Step::Advanced => video::preload(view, Step::Materials.key()),
            _ => {}
        }
        let tutorial = matches!(step, Step::Tutorial | Step::Advanced | Step::Materials);
        let split = tutorial || step == Step::Finish;
        let service = matches!(step, Step::Services | Step::Writing);
        let permission = matches!(step, Step::Microphone | Step::Accessibility);
        let (check, request, pane) = if step == Step::Microphone {
            (
                "check_microphone_permission",
                "request_microphone_permission",
                "microphone",
            )
        } else {
            (
                "check_accessibility_permission",
                "request_accessibility_permission",
                "accessibility",
            )
        };
        if permission {
            view.read(check);
        }
        let status = view.data(check).as_str().unwrap_or_default();
        let ready = match step {
            Step::Microphone | Step::Accessibility => matches!(status, "granted" | "notApplicable"),
            Step::Services if multimodal => view.data("get_credentials")["omniConfigured"] == true,
            Step::Services => view.data("get_credentials")["asrConfigured"] == true,
            Step::Writing => view.data("get_credentials")["llmConfigured"] == true,
            Step::Shortcut => view.prefs()["dictationHotkey"]["primary"]
                .as_str()
                .is_some_and(|key| !key.is_empty()),
            _ => true,
        };
        if !view.busy(request) && view.settled(check) {
            if let Some(before) = self.requesting.take() {
                if view.success(request) > before && !ready {
                    view.run("open_system_settings", json!({"pane":pane}), &[]);
                }
            }
        }
        let mut advance = None;
        if service && view.settled("get_credentials") {
            if let Some(previous) = self.checking.take() {
                if view.revision("get_credentials") > previous && ready {
                    advance = Some("done");
                } else {
                    self.config_required = true;
                }
            }
        }
        let pending = self.checking.is_some() || self.requesting.is_some() || advance.is_some();
        let blocked = |view: &View<'_>, settings: &Settings| {
            pending
                || settings.services.pending()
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
                ui.add(egui::Image::from_texture(logo).fit_to_exact_size(egui::Vec2::splat(25.0)));
            }
            ui.label(RichText::new("OpenLess").font(design::semibold(17.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if controls::action(
                    ui,
                    view.t("desktopGuide.skipAll"),
                    "arrowRight",
                    false,
                    !blocked(view, settings),
                ) {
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
            Step::Finish => ("desktopGuide.finishTitle", "desktopGuide.finishBody"),
            Step::Loading | Step::Done => return,
        };
        let mut key = crate::settings::keycap(&view.prefs()["dictationHotkey"], view);
        if key.is_empty() {
            key = "Fn".into();
        }
        let name = if self.name.trim().is_empty() {
            String::new()
        } else {
            let separator = if view.locale.starts_with("zh") {
                "，"
            } else {
                ", "
            };
            format!("{separator}{}", self.name.trim())
        };
        let heading = view
            .t(title)
            .replace("{{name}}", &name)
            .replace("{{key}}", &key);
        let mut bounds = ui.available_rect_before_wrap();
        let mut footer_rect = bounds;
        footer_rect.min.y = footer_rect.max.y - 32.0;
        bounds.max.y = footer_rect.min.y - 16.0;
        let mut footer = design::child(ui, footer_rect, "guide-options");
        footer.horizontal_centered(|ui| {
            if !split
                && step != Step::Welcome
                && controls::action(
                    ui,
                    view.t("desktopGuide.later"),
                    "",
                    false,
                    !blocked(view, settings),
                )
            {
                advance = Some("later");
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                Settings::guide_language(ui, view);
                ui.label(
                    RichText::new("Language:")
                        .size(12.5)
                        .color(design::secondary(ui)),
                );
            });
        });
        let width = if split { 960.0 } else { 600.0 };
        let max_height = (bounds.height() - 58.0).max(80.0);
        let height = if split {
            max_height.min(420.0)
        } else {
            (ui.ctx().content_rect().height() * ui.ctx().zoom_factor() - 340.0)
                .clamp(160.0, 370.0)
                .min(max_height)
        };
        let area = egui::Rect::from_center_size(
            bounds.center(),
            egui::vec2((bounds.width().min(width) - 12.0).max(1.0), height + 58.0),
        );
        let mut stage = design::child(ui, area, "onboarding-stage");
        let ui = &mut stage;
        ScrollArea::vertical()
            .id_salt(("onboarding", index))
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let offset = (height - self.content_height).max(0.0) / 2.0;
                if self.content_height > 0.0 && offset > 0.0 {
                    ui.add_space(offset);
                }
                let measured = ui.vertical(|ui| {
                    let copy = view.t(body).replace(
                        "{{path}}",
                        &format!(
                            "{} → {}",
                            view.t("nav.group.style"),
                            view.t("appStyles.title")
                        ),
                    );
                    if tutorial && ui.available_width() > 740.0 {
                        ui.columns(2, |panels| {
                            panels[0].add_space(40.0);
                            self.lesson(&mut panels[0], view, &heading, &copy, &key);
                            self.video.show(&mut panels[1], view, step.key());
                        });
                        return;
                    }
                    if tutorial {
                        self.lesson(ui, view, &heading, &copy, &key);
                        self.video.show(ui, view, step.key());
                        return;
                    }
                    let size = if step == Step::Welcome { 28.0 } else { 22.0 };
                    ui.label(
                        RichText::new(heading.clone())
                            .font(design::semibold(size))
                            .line_height(Some(size * 1.35)),
                    );
                    ui.add_space(12.0);
                    controls::description(ui, &copy);
                    ui.add_space(if step == Step::Welcome { 4.0 } else { 16.0 });
                    ui.with_layout(Layout::top_down(Align::Min), |ui| match step {
                        Step::Welcome => {
                            controls::description(ui, view.t("desktopGuide.welcomeBody"));
                            ui.add_space(24.0);
                            let field = ui.add(
                                egui::TextEdit::singleline(&mut self.name)
                                    .char_limit(40)
                                    .min_size(egui::vec2(0.0, 42.0))
                                    .align(egui::Align2::LEFT_CENTER)
                                    .desired_width(f32::INFINITY)
                                    .hint_text(view.t("desktopGuide.name")),
                            );
                            if field.lost_focus()
                                && ui.input(|input| input.key_pressed(egui::Key::Enter))
                                && !blocked(view, settings)
                            {
                                advance = Some("done");
                            }
                            ui.add_space(14.0);
                            self.welcome.show(ui, view);
                        }
                        Step::Microphone | Step::Accessibility => {
                            controls::permission(ui, view, step, status, ready)
                        }
                        Step::Pipeline => controls::pipeline(ui, view, mode),
                        Step::Services | Step::Writing => {
                            ui.horizontal(|ui| {
                                ui.weak(view.t(if ready {
                                    "desktopGuide.configured"
                                } else {
                                    "desktopGuide.notConfigured"
                                }));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui
                                        .add_enabled(
                                            !blocked(view, settings),
                                            egui::Button::new(view.t("desktopGuide.configure")),
                                        )
                                        .clicked()
                                    {
                                        self.editing = true;
                                        self.config_required = false;
                                    }
                                });
                            });
                            if self.config_required && !ready {
                                ui.colored_label(
                                    ui.visuals().error_fg_color,
                                    view.t("desktopGuide.configRequired"),
                                );
                            }
                        }
                        Step::Shortcut => {
                            design::panel(ui)
                                .inner_margin(20)
                                .fill(ui.visuals().faint_bg_color)
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal_wrapped(|ui| {
                                        icons::icon(
                                            ui,
                                            "keyboard",
                                            24.0,
                                            ui.visuals().text_color(),
                                        );
                                        settings.dictation_shortcut(ui, view);
                                    });
                                });
                            ui.weak(view.t(if cfg!(windows) {
                                "desktopGuide.windowsShortcutHint"
                            } else {
                                "desktopGuide.shortcutHint"
                            }));
                            let usage = match view.prefs()["hotkey"]["mode"].as_str() {
                                Some("hold") => "hotkey.usageHold",
                                Some("auto") => "hotkey.usageAuto",
                                _ => "hotkey.usageToggle",
                            };
                            controls::description(ui, &view.t(usage).replace("{{trigger}}", &key));
                        }
                        Step::Finish => {
                            if self.answers.values().any(|answer| answer == "later") {
                                ui.weak(view.t("desktopGuide.finishPending"));
                            }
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
                if (self.content_height - measured.response.rect.height()).abs() > 0.5 {
                    self.content_height = measured.response.rect.height();
                    ui.ctx().request_discard("centre onboarding content");
                }
            });
        let actions = egui::Rect::from_min_max(
            area.left_top() + egui::vec2(0.0, height + 16.0),
            area.right_bottom(),
        );
        let mut actions = design::child(ui, actions, "onboarding-actions");
        actions.horizontal_centered(|ui| {
            let enabled = !blocked(view, settings);
            if let Some(previous) = steps[..index].last().copied() {
                if controls::action(ui, view.t("desktopGuide.back"), "chevLeft", false, enabled) {
                    self.step = previous;
                }
            }
            if split {
                controls::progress(ui, step);
            }
            if permission
                && !ready
                && controls::action(
                    ui,
                    view.t("desktopGuide.recheck"),
                    "",
                    false,
                    enabled && !view.loading(check),
                )
            {
                view.actions.invalidate.push(check);
            }
            let next_label = match step {
                Step::Welcome => "desktopGuide.start",
                Step::Finish => "desktopGuide.enter",
                Step::Shortcut => "desktopGuide.keepShortcut",
                Step::Services | Step::Writing => "desktopGuide.checkConfig",
                _ if permission && !ready => {
                    if cfg!(windows)
                        || step == Step::Accessibility
                        || matches!(status, "denied" | "restricted")
                    {
                        "desktopGuide.openPermissions"
                    } else {
                        "desktopGuide.authorize"
                    }
                }
                _ => "desktopGuide.next",
            };
            let busy = !enabled
                || (permission
                    && (status.is_empty()
                        || status == "noDevice"
                        || view.loading(check)
                        || view.busy(request)))
                || (step == Step::Pipeline && (mode == "deepseek" || !view.prefs().is_object()))
                || (service && view.loading("get_credentials"))
                || (step == Step::Shortcut && (!ready || view.loading("get_settings_snapshot")));
            let next = ui
                .with_layout(Layout::right_to_left(Align::Center), |ui| {
                    controls::action(ui, view.t(next_label), "arrowRight", true, !busy)
                })
                .inner;
            if next {
                if permission && !ready {
                    if cfg!(windows) && step == Step::Microphone {
                        view.run(
                            "open_system_settings",
                            json!({"pane":pane}),
                            &["check_microphone_permission"],
                        );
                    } else {
                        self.requesting = Some(view.success(request));
                        let refresh: &'static [_] = if step == Step::Microphone {
                            &["check_microphone_permission"]
                        } else {
                            &["check_accessibility_permission"]
                        };
                        view.run(request, json!({}), refresh);
                    }
                } else if service {
                    self.checking = Some(view.revision("get_credentials"));
                    view.actions.invalidate.push("get_credentials");
                    ui.ctx().request_repaint();
                } else if step == Step::Finish {
                    finish = Some(false);
                } else {
                    advance = Some("done");
                }
            }
        });
        if self.editing {
            let kind = if step == Step::Writing {
                1
            } else if multimodal {
                2
            } else {
                0
            };
            let modal_id = egui::Id::unique("guide-setup");
            let dark = ui.visuals().dark_mode;
            let card_fill = if dark {
                egui::Color32::from_rgb(30, 31, 35)
            } else {
                egui::Color32::WHITE
            };
            let card_stroke = egui::Stroke::new(
                1.0,
                if dark {
                    egui::Color32::from_rgb(52, 53, 58)
                } else {
                    egui::Color32::from_rgb(228, 228, 231)
                },
            );
            let modal = egui::Modal::new(modal_id)
                .backdrop_color(egui::Color32::from_rgba_unmultiplied(0, 0, 0, 144))
                .frame(
                    egui::Frame::new()
                        .fill(card_fill)
                        .stroke(card_stroke)
                        .corner_radius(22)
                        .inner_margin(24),
                )
                .show(ui.ctx(), |ui| {
                    let mut close_or_done = false;
                    crate::motion::paint_modal_enter(ui, modal_id, |ui| {
                        let screen = ui.ctx().content_rect();
                        ui.set_width((screen.width() - 96.0).clamp(200.0, 800.0));
                        let close = ui
                            .horizontal(|ui| {
                                ui.label(RichText::new(&heading).font(design::semibold(19.0)));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    design::icon_button(
                                        ui,
                                        "x",
                                        view.t("common.close"),
                                        28.0,
                                        !blocked(view, settings),
                                    )
                                    .clicked()
                                })
                                .inner
                            })
                            .inner;
                        ui.weak(view.t("settings.channels.autoSaveHint"));
                        ui.separator();
                        // The channel list can grow after an async refresh. Keep the actions outside its scroll area.
                        let height = (screen.height() - 248.0).clamp(90.0, 460.0);
                        let setup_scroll = ScrollArea::vertical()
                            .id_salt("setup-channels")
                            .max_height(height)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                settings.services.setup(ui, view, kind);
                            });
                        design::scroll_fade_masks(ui, &setup_scroll, card_fill, 22.0);
                        ui.separator();
                        let done = ui
                            .horizontal(|ui| {
                                ui.weak(view.t("modal.autoSaveHint"));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    design::primary_pill_button(
                                        ui,
                                        view.t("settings.channels.done"),
                                        !blocked(view, settings),
                                    )
                                    .clicked()
                                })
                                .inner
                            })
                            .inner;
                        close_or_done = close || done;
                    });
                    close_or_done
                });
            if (modal.inner || modal.should_close()) && !blocked(view, settings) {
                settings.services.select(kind);
                self.editing = false;
                view.actions.invalidate.push("get_credentials");
            }
        }
        if let Some(answer) = advance {
            if step == Step::Pipeline && multimodal {
                self.answers.remove("polish");
            }
            self.answers.insert(step.key().to_owned(), answer.into());
            self.step = steps.get(index + 1).copied().unwrap_or(Step::Finish);
        }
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
            self.content_height = 0.0;
            self.config_required = false;
            self.editing = false;
            self.video = video::Player::default();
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
        ui.add(egui::Label::new(RichText::new(heading).font(design::semibold(24.0))).wrap());
        ui.add_space(16.0);
        let selection = crate::settings::keycap(&view.prefs()["selectionPolishHotkey"], view);
        let usage = match view.prefs()["hotkey"]["mode"].as_str() {
            Some("hold") => "hotkey.usageHold",
            Some("auto") => "hotkey.usageAuto",
            _ => "hotkey.usageToggle",
        };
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
                (
                    "keyboard",
                    view.t(usage).replace("{{trigger}}", shortcut_label),
                ),
                ("sparkle", body.to_owned()),
            ],
        };
        for (icon, text) in points.into_iter().filter(|(_, text)| !text.is_empty()) {
            ui.horizontal_top(|ui| {
                icons::icon(ui, icon, 17.0, ui.visuals().weak_text_color());
                ui.add(
                    egui::Label::new(RichText::new(text).size(14.0).line_height(Some(23.0))).wrap(),
                );
            });
        }
    }
}
