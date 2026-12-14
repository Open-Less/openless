use super::components::{ButtonSize, ButtonVariant, PillSize, PillTone, SelectOption};
use super::{Desktop, Page};
use crate::locale::LANGUAGES;
use gpui::{Animation, AnimationExt, Context, Corner, Div, FontWeight, Window, div, prelude::*, px};
use openless_core::{PermissionState, UserPreferences, shared_types::PipelineMode};

const STEPS: [&str; 11] = [
    "welcome",
    "microphone",
    "accessibility",
    "mode",
    "recognition",
    "polish",
    "shortcut",
    "tutorialShortcut",
    "tutorialAdvanced",
    "tutorialMaterials",
    "finish",
];

struct Flow {
    steps: Vec<&'static str>,
    index: usize,
    omni: bool,
}

impl Flow {
    fn new(view: &Desktop) -> Self {
        let prefs = view.backend.get_preferences();
        let omni =
            prefs.multimodal_pipeline_enabled && prefs.pipeline_mode == PipelineMode::Multimodal;
        let steps: Vec<_> = STEPS
            .into_iter()
            .filter(|step| {
                (cfg!(target_os = "macos") || *step != "accessibility")
                    && (!omni || *step != "polish")
            })
            .collect();
        let current = view
            .settings
            .onboarding_step
            .as_deref()
            .unwrap_or("welcome");
        let index = steps
            .iter()
            .position(|step| *step == current)
            .unwrap_or_else(|| {
                steps
                    .iter()
                    .position(|s| *s == "recognition")
                    .unwrap_or_default()
            });
        Self { steps, index, omni }
    }

    fn step(&self) -> &'static str {
        self.steps[self.index]
    }

    fn title(&self, step: &str, view: &Desktop, shortcut: &str) -> String {
        let key = match step {
            "welcome" => "desktopGuide.title".to_owned(),
            "recognition" if self.omni => "desktopGuide.omniTitle".to_owned(),
            _ => format!("desktopGuide.{step}Title"),
        };
        let name = &view.settings.onboarding_name;
        let suffix = if name.is_empty() {
            String::new()
        } else if view.language() == "zh" {
            format!("，{name}")
        } else {
            format!(", {name}")
        };
        view.t(&key)
            .replace("{{name}}", &suffix)
            .replace("{{key}}", shortcut)
    }

    fn configured(&self, view: &Desktop) -> bool {
        view.data
            .credentials
            .as_ref()
            .is_some_and(|status| match self.step() {
                "polish" => status.llm_configured,
                _ if self.omni => status.omni_configured,
                _ => status.asr_configured,
            })
    }
}

fn granted(permission: Option<PermissionState>) -> bool {
    matches!(
        permission,
        Some(PermissionState::Granted | PermissionState::Unsupported)
    )
}

impl Desktop {
    pub(super) fn setup_name(&self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.settings.onboarding_name.clone();
        let hint = self.t("desktopGuide.name");
        let changed = self.input.read(cx).value().as_str() != name;
        self.input.update(cx, |field, cx| {
            field.set_placeholder(hint, window, cx);
            if changed {
                field.set_value(name, window, cx);
            }
        });
    }

    fn guide_name(&self, cx: &Context<Self>) -> String {
        let raw = self.input.read(cx).value();
        let mut length = 0;
        raw.trim()
            .chars()
            .take_while(|c| {
                length += c.len_utf16();
                length <= 40
            })
            .collect()
    }

    fn guide_step(&mut self, answer: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        let flow = Flow::new(self);
        let current = flow.step();
        let next = if answer.is_none() {
            flow.index.saturating_sub(1)
        } else {
            (flow.index + 1).min(flow.steps.len() - 1)
        };
        let name = self.guide_name(cx);
        self.notice = None;
        self.cancel_capture(cx);
        if self.preference(window, cx, |settings| {
            settings.onboarding_step = Some(flow.steps[next].into());
            settings.onboarding_name = name;
            if let Some(answer) = answer {
                settings
                    .onboarding_answers
                    .insert(current.into(), answer.into());
            }
        }) {
            window.focus(&self.focus);
            self.reload(cx);
        }
    }

    fn leave_guide(&mut self, finished: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        let flow = Flow::new(self);
        let name = self.guide_name(cx);
        if self.preference(window, cx, |prefs| {
            prefs.onboarding_name = name;
            prefs.onboarding_completed = finished || prefs.onboarding_completed;
            prefs.onboarding_step = (!finished).then(|| flow.step().to_owned());
            if finished || flow.step().starts_with("tutorial") || flow.step() == "finish" {
                prefs.tutorials.insert(
                    "desktop-guide".into(),
                    serde_json::json!({
                        "appVersion":env!("CARGO_PKG_VERSION"),"revision":1,
                        "completedAt":chrono::Utc::now().to_rfc3339(),"skipped":!finished
                    }),
                );
            }
        }) {
            self.navigate(Page::Overview, window, cx);
        }
    }

    pub(super) fn explore_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_guide(false, window, cx);
    }

    pub(super) fn permission_action(&mut self, mic: bool, cx: &mut Context<Self>) {
        let state = if mic {
            self.data.mic
        } else {
            self.data.accessibility
        };
        if state == Some(PermissionState::NoDevice) {
            self.reload(cx);
            return;
        }
        #[cfg(target_os = "macos")]
        if mic
            && matches!(
                state,
                Some(PermissionState::Denied | PermissionState::Restricted)
            )
        {
            cx.open_url(
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone",
            );
            return;
        }
        #[cfg(windows)]
        if mic {
            cx.open_url("ms-settings:privacy-microphone");
            return;
        }
        let open_accessibility_pane = cfg!(target_os = "macos")
            && !mic
            && matches!(
                state,
                Some(PermissionState::Denied | PermissionState::Restricted)
            );
        let backend = self.backend.clone();
        self.perform(cx, async move {
            let platform = &backend.services().platform;
            if mic {
                platform.request_microphone_permission().await?;
            } else {
                platform.request_accessibility_permission().await?;
            }
            Ok(())
        });
        if open_accessibility_pane {
            cx.open_url(
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
            );
        }
    }

    pub(super) fn permission_controls(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let mut panel = div()
            .w_full()
            .flex()
            .flex_col()
            .child(self.section_title(self.t("modal.sections.privacy")));
        for (idx, (key, state, mic)) in [
            ("onboarding.micTitle", self.data.mic, true),
            (
                "onboarding.accessibilityTitle",
                self.data.accessibility,
                false,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if !mic && !cfg!(target_os = "macos") {
                continue;
            }
            let control: gpui::AnyElement = if granted(state) {
                self.pill(
                    self.t(if state == Some(PermissionState::Unsupported) {
                        "onboarding.actionNotApplicable"
                    } else {
                        "onboarding.actionGranted"
                    }),
                    PillTone::Ok,
                    PillSize::Md,
                )
                .into_any_element()
            } else if state == Some(PermissionState::NoDevice) {
                self.pill(
                    self.t("desktopGuide.unavailable"),
                    PillTone::Warn,
                    PillSize::Md,
                )
                .into_any_element()
            } else {
                self.ol_button(
                    key,
                    self.t("onboarding.actionGrant"),
                    ButtonVariant::Blue,
                    ButtonSize::Sm,
                    cx,
                    move |view, _, cx| view.permission_action(mic, cx),
                )
                .into_any_element()
            };
            panel = panel.child(self.setting_row_2col(self.t(key), None, idx == 0, control));
        }
        panel.child(div().pt(px(10. * s)).child(self.ol_button_icon(
            "refresh-permissions",
            "refresh",
            self.t("desktopGuide.recheck"),
            ButtonVariant::Secondary,
            ButtonSize::Sm,
            cx,
            |view, _, cx| view.reload(cx),
        )))
    }

    pub(super) fn guide_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending || self.binding_shortcut || self.page != Page::Guide {
            return;
        }
        let flow = Flow::new(self);
        match flow.step() {
            "finish" => self.leave_guide(true, window, cx),
            "microphone" if !granted(self.data.mic) => self.permission_action(true, cx),
            "accessibility" if !granted(self.data.accessibility) => {
                self.permission_action(false, cx)
            }
            "recognition" | "polish" => {
                if self.loading {
                    return;
                }
                if !flow.configured(self) {
                    self.notice = Some(self.t("desktopGuide.configRequired"));
                    self.reload(cx);
                } else {
                    self.guide_step(Some("done"), window, cx);
                }
            }
            "shortcut"
                if self
                    .backend
                    .get_preferences()
                    .dictation_hotkey
                    .is_unassigned() =>
            {
                self.notice = Some(self.t("desktopGuide.shortcutHint"));
                cx.notify();
            }
            "mode" if self.backend.get_preferences().pipeline_mode == PipelineMode::Deepseek => {}
            _ => self.guide_step(Some("done"), window, cx),
        }
    }

    fn guide_tutorial(
        &self,
        step: &str,
        prefs: &UserPreferences,
        key: &str,
        cx: &Context<Self>,
    ) -> (Div, Div) {
        let s = self.scale();
        let mut points = div().flex().flex_col().gap(px(14. * s));
        let clip = match step {
            "tutorialAdvanced" => {
                if let Some(binding) = prefs
                    .selection_polish_hotkey
                    .as_ref()
                    .filter(|b| !b.is_unassigned())
                {
                    points =
                        points.child(self.t("desktopGuide.tutorialAdvancedSelection").replace(
                            "{{key}}",
                            &binding.display_label(self.backend.platform_profile()),
                        ));
                }
                let path = format!(
                    "{} → {}",
                    self.t("nav.group.style"),
                    self.t("appStyles.title")
                );
                points = points.child(
                    self.t("desktopGuide.tutorialAdvancedAutoStyle")
                        .replace("{{path}}", &path),
                );
                "easier-dictation"
            }
            "tutorialMaterials" => {
                points = points
                    .child(self.t("desktopGuide.tutorialMaterialsBody"))
                    .child(
                        self.t("desktopGuide.tutorialMaterialsContinuous")
                            .replace("{{key}}", key),
                    );
                "continuous-dictation-assets"
            }
            _ => {
                let mode = match prefs.hotkey.mode {
                    openless_core::HotkeyMode::Hold => "settings.recording.modeHold",
                    openless_core::HotkeyMode::Auto => "settings.recording.modeAuto",
                    _ => "settings.recording.modeToggle",
                };
                points = points
                    .child(
                        self.row()
                            .child(crate::assets::icon("keyboard"))
                            .child(key.to_owned())
                            .child(self.t(mode)),
                    )
                    .child(self.t("desktopGuide.tutorialShortcutBody"));
                "shortcut-polish"
            }
        };
        let url = format!("https://openless.top/assets/docs/media/{clip}.mp4");
        let poster = format!("https://openless.top/assets/docs/media/{clip}-poster.jpg");
        let player = self
            .card()
            .id("guide-video")
            .relative()
            .overflow_hidden()
            .p_0()
            .cursor_pointer()
            .justify_center()
            .items_center()
            .h(px(255. * s))
            .tab_index(0)
            .child(
                gpui::img(poster)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(gpui::ObjectFit::Contain),
            )
            .child(
                self.row()
                    .justify_center()
                    .size(px(48. * s))
                    .rounded_full()
                    .bg(self.colors.surface.opacity(0.92))
                    .shadow(self.colors.shadow_sm())
                    .child(crate::assets::icon("play").size(px(21. * s))),
            )
            .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url)));
        (points, div().child(player))
    }

    pub(super) fn guide(&self, cx: &Context<Self>) -> Div {
        let flow = Flow::new(self);
        let step = flow.step();
        let s = self.scale();
        let prefs = self.backend.get_preferences();
        let key = if prefs.dictation_hotkey.is_unassigned() {
            "Fn".to_owned()
        } else {
            prefs
                .dictation_hotkey
                .display_label(self.backend.platform_profile())
        };
        let tutorial = step.starts_with("tutorial");
        let split = tutorial || step == "finish";
        let wide = split && self.settings_ui.viewport.width >= px(770. * s);
        let colors = self.colors;
        let size = if step == "welcome" { 28. } else { 22. };
        let mut copy = div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(px(12. * s))
            .text_color(colors.secondary)
            .text_size(px(14. * s))
            .line_height(px(26.6 * s))
            .child(
                div()
                    .text_size(px(size * s))
                    .line_height(px(size * 1.35 * s))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(colors.ink)
                    .mb(px(8. * s))
                    .child(flow.title(step, self, &key)),
            );
        if !tutorial {
            let label = match step {
                "welcome" => "desktopGuide.intro".into(),
                "recognition" if flow.omni => "desktopGuide.omniBody".into(),
                _ => format!("desktopGuide.{step}Body"),
            };
            copy = copy.child(self.t(&label).replace("{{key}}", &key));
        }
        let mut other = None;
        let mut primary = "desktopGuide.next";
        let mut disabled = self.pending || self.binding_shortcut;
        match step {
            "welcome" => {
                primary = "desktopGuide.start";
                copy = copy
                    .child(self.t("desktopGuide.welcomeBody"))
                    .child(
                        div()
                            .mt(px(14. * s))
                            .child(self.text_field(&self.input).height(42.0).cleanable(true)),
                    )
                    .child(
                        self.row()
                            .mt(px(4. * s))
                            .flex_wrap()
                            .gap(px(8. * s))
                            .child(self.import_button(cx))
                            .child(self.ol_button_icon(
                                "restore",
                                "cloud",
                                self.t("cloudSync.restore"),
                                ButtonVariant::Secondary,
                                ButtonSize::Sm,
                                cx,
                                |view, window, cx| view.navigate(Page::Sync, window, cx),
                            )),
                    );
            }
            "microphone" | "accessibility" => {
                let mic = step == "microphone";
                let permission = if mic {
                    self.data.mic
                } else {
                    self.data.accessibility
                };
                if !granted(permission) {
                    primary =
                        if mic && !cfg!(windows) && permission == Some(PermissionState::Unknown) {
                            "desktopGuide.authorize"
                        } else {
                            "desktopGuide.openPermissions"
                        };
                    disabled |=
                        permission.is_none() || permission == Some(PermissionState::NoDevice);
                }
                let label = if granted(permission) {
                    "desktopGuide.allowed"
                } else if permission == Some(PermissionState::NoDevice) {
                    "desktopGuide.unavailable"
                } else {
                    "desktopGuide.pending"
                };
                let tone = if granted(permission) {
                    PillTone::Ok
                } else if permission == Some(PermissionState::NoDevice) {
                    PillTone::Warn
                } else {
                    PillTone::Default
                };
                copy = copy
                    .child(
                        self.row()
                            .gap(px(8. * s))
                            .child(crate::assets::icon(if mic { "mic" } else { "shield" }).size(px(16. * s)))
                            .child(self.pill(self.t(label), tone, PillSize::Md)),
                    )
                    .child(self.label(self.t(if mic && cfg!(windows) {
                        "desktopGuide.windowsMicrophoneHint"
                    } else if mic {
                        "desktopGuide.microphoneHint"
                    } else {
                        "desktopGuide.accessibilityHint"
                    })));
            }
            "mode" => {
                disabled |= prefs.pipeline_mode == PipelineMode::Deepseek;
                let mut modes = self.row().flex_wrap().gap(px(12. * s));
                for (mode, id, icon) in [
                    (PipelineMode::Traditional, "traditional", "mic"),
                    (PipelineMode::Multimodal, "multimodal", "sparkle"),
                ] {
                    let selected = prefs.pipeline_mode == mode;
                    modes = modes.child(
                        self.card()
                            .id(id)
                            .flex_1()
                            .min_w(px(180. * s))
                            .tab_index(0)
                            .cursor_pointer()
                            .border_1()
                            .border_color(if selected {
                                colors.blue
                            } else {
                                gpui::transparent_black()
                            })
                            .when(selected, |card| card.bg(colors.blue_soft))
                            .hover(move |card| card.border_color(colors.blue))
                            .child(
                                self.row()
                                    .child(
                                        crate::assets::icon(icon)
                                            .size(px(16. * s))
                                            .text_color(if selected { colors.blue } else { colors.ink_2 }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(colors.ink)
                                            .child(self.t(&format!("desktopGuide.{id}"))),
                                    )
                                    .when(selected, |row| {
                                        row.child(
                                            crate::assets::icon("check")
                                                .size(px(14. * s))
                                                .text_color(colors.blue),
                                        )
                                    }),
                            )
                            .child(self.label(self.t(&format!("desktopGuide.{id}Hint"))))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.update_setting(cx, move |p| {
                                    p.pipeline_mode = mode;
                                    p.multimodal_pipeline_enabled =
                                        mode == PipelineMode::Multimodal;
                                })
                            })),
                    );
                }
                copy = copy.child(modes);
            }
            "recognition" | "polish" => {
                let configured = flow.configured(self);
                let kind = if step == "polish" {
                    "llm"
                } else if flow.omni {
                    "omni"
                } else {
                    "asr"
                };
                primary = "desktopGuide.checkConfig";
                disabled |= self.loading;
                copy = copy.child(
                    self.card()
                        .flex_row()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(4. * s))
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(colors.ink)
                                        .child(self.t(&format!("modal.serviceViews.{kind}"))),
                                )
                                .child(self.pill(
                                    self.t(if configured {
                                        "desktopGuide.configured"
                                    } else {
                                        "desktopGuide.notConfigured"
                                    }),
                                    if configured {
                                        PillTone::Ok
                                    } else {
                                        PillTone::Default
                                    },
                                    PillSize::Sm,
                                )),
                        )
                        .child(self.ol_button(
                            "configure",
                            self.t(if configured {
                                "desktopGuide.edit"
                            } else {
                                "desktopGuide.configure"
                            }),
                            if configured {
                                ButtonVariant::Secondary
                            } else {
                                ButtonVariant::Blue
                            },
                            ButtonSize::Sm,
                            cx,
                            move |view, window, cx| {
                                view.navigate(Page::Services, window, cx);
                                view.detail = Some(kind);
                            },
                        )),
                );
            }
            "shortcut" => {
                primary = "desktopGuide.keepShortcut";
                disabled |= prefs.dictation_hotkey.is_unassigned();
                copy = copy
                    .child(self.card().child(self.shortcut_row(
                        "dictation",
                        self.t("settings.recording.hotkeyLabel"),
                        &prefs,
                        cx,
                    )))
                    .child(self.label(self.t(if cfg!(windows) {
                        "desktopGuide.windowsShortcutHint"
                    } else {
                        "desktopGuide.shortcutHint"
                    })));
            }
            "finish" => {
                primary = "desktopGuide.enter";
                let mut summary = self.card().gap(px(10. * s));
                for &id in flow.steps.iter().filter(|id| {
                    matches!(
                        **id,
                        "microphone" | "accessibility" | "recognition" | "polish" | "shortcut"
                    )
                }) {
                    let done = self
                        .settings
                        .onboarding_answers
                        .get(id)
                        .is_some_and(|v| v == "done");
                    summary = summary.child(
                        self.row()
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(13.5 * s))
                                    .text_color(colors.ink)
                                    .child(flow.title(id, self, &key)),
                            )
                            .child(self.pill(
                                self.t(if done {
                                    "desktopGuide.allSet"
                                } else {
                                    "desktopGuide.deferred"
                                }),
                                if done {
                                    PillTone::Ok
                                } else {
                                    PillTone::Default
                                },
                                PillSize::Sm,
                            )),
                    );
                }
                other = Some(summary);
            }
            _ => {
                let (points, player) = self.guide_tutorial(step, &prefs, &key, cx);
                copy = copy.child(points);
                other = Some(player);
            }
        }
        let content = div()
            .flex()
            .flex_col()
            .gap(px(20. * s))
            .py(px(8. * s))
            .px(px(6. * s))
            .when(wide, |row| row.flex_row().items_center().gap(px(40. * s)))
            .child(copy.when(wide, |copy| copy.flex_1()))
            .when_some(other, |row, other| {
                row.child(other.when(wide, |other| other.flex_1()))
            });
        let transition = Animation::new(std::time::Duration::from_millis(170))
            .with_easing(gpui::ease_out_quint());
        let height = (f32::from(self.settings_ui.viewport.height) / s - 340.).clamp(160., 370.);
        let stage = div()
            .id(step)
            .flex()
            .flex_col()
            .h(px(height * s))
            .min_h_0()
            .overflow_y_scroll()
            .child(div().flex_1())
            .child(content.flex_shrink_0().with_animation(
                ("guide", flow.index),
                transition,
                |node, t| node.opacity(t),
            ))
            .child(div().flex_1());
        let actions = self
            .row()
            .flex_wrap()
            .px(px(6. * s))
            .pt(px(16. * s))
            .when(flow.index > 0, |row| {
                row.child(self.ol_button(
                    "previous",
                    self.t("desktopGuide.back"),
                    ButtonVariant::Secondary,
                    ButtonSize::Md,
                    cx,
                    |view, window, cx| view.guide_step(None, window, cx),
                ))
            })
            .child(div().flex_1())
            .when(matches!(step, "microphone" | "accessibility"), |row| {
                row.child(self.ol_button_icon(
                    "recheck",
                    "refresh",
                    self.t("desktopGuide.recheck"),
                    ButtonVariant::Secondary,
                    ButtonSize::Md,
                    cx,
                    |view, _, cx| view.reload(cx),
                ))
            })
            .child(
                self.ol_button(
                    "next",
                    self.t(primary),
                    ButtonVariant::Primary,
                    ButtonSize::Lg,
                    cx,
                    move |view, window, cx| {
                        if !disabled {
                            view.guide_next(window, cx);
                        }
                    },
                )
                .min_w(px(156. * s))
                .child(crate::assets::icon("arrowRight").size(px(16. * s)))
                .when(disabled, |b| b.opacity(0.45)),
            );
        let mut footer = self.row().flex_wrap().justify_between().py(px(18. * s));
        if !split && step != "welcome" {
            footer = footer.child(self.ol_button(
                "later",
                self.t("desktopGuide.later"),
                ButtonVariant::Ghost,
                ButtonSize::Sm,
                cx,
                |view, window, cx| view.guide_step(Some("later"), window, cx),
            ));
        }
        if step == "welcome" {
            let mut locale_options = Vec::with_capacity(LANGUAGES.len() + 1);
            locale_options.push(SelectOption::new(
                "system",
                self.t("settings.language.followSystem"),
            ));
            for (code, label) in LANGUAGES {
                locale_options.push(SelectOption::new(code, label));
            }
            let current_locale_label = locale_options
                .iter()
                .find(|opt| opt.value == self.settings.locale)
                .map(|opt| opt.label.clone())
                .unwrap_or_else(|| self.t("settings.language.followSystem"));
            footer = footer.child(div().flex_1()).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10. * s))
                    .child(
                        div()
                            .text_size(px(12.5 * s))
                            .text_color(colors.ink_3)
                            .child(self.t("settings.language.title")),
                    )
                    .child(div().w(px(176. * s)).child(self.ol_select(
                        "guide-locale",
                        current_locale_label,
                        self.settings.locale.clone(),
                        locale_options,
                        Corner::BottomRight,
                        Some(colors.surface_2),
                        160.0,
                        cx,
                        |view, code, window, cx| {
                            if view.preference(window, cx, |prefs| prefs.locale = code) {
                                let hint = view.t("desktopGuide.name");
                                view.input
                                    .update(cx, |field, cx| field.set_placeholder(hint, window, cx));
                            }
                        },
                    ))),
            );
        }
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .px(px(32. * s))
            .bg(colors.surface)
            .child(
                self.row()
                    .justify_between()
                    .pt(px(if cfg!(windows) { 24. } else { 48. } * s))
                    .pb(px(12. * s))
                    .child(
                        self.row()
                            .text_size(px(17. * s))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(
                                gpui::img(crate::assets::app_icon())
                                    .size(px(25. * s))
                                    .rounded(px(6. * s)),
                            )
                            .child("OpenLess"),
                    )
                    .child(
                        self.ol_button(
                            "explore",
                            self.t("desktopGuide.skipAll"),
                            ButtonVariant::Text,
                            ButtonSize::Sm,
                            cx,
                            |view, window, cx| view.explore_first(window, cx),
                        )
                        .child(crate::assets::icon("arrowRight").size(px(14. * s))),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .w_full()
                            .max_w(px(if split { 960. } else { 600. } * s))
                            .max_h(gpui::relative(1.))
                            .child(stage)
                            .when_some(self.notice.clone(), |panel, error| {
                                panel.child(self.label(error))
                            })
                            .child(actions),
                    ),
            )
            .child(footer)
    }
}
