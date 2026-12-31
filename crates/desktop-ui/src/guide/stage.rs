use super::setup::Setup;
use super::*;
use crate::locale::LANGUAGES;
use gpui_component::input::Input;
use openless_core::{HotkeyMode, permissions::PermissionTarget, shared_types::PipelineMode};

impl Workspace {
    pub(super) fn guide_link_button(
        &self,
        id: &'static str,
        label_text: SharedString,
        url: &'static str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let p = self.p;
        p.button(id, label_text)
            .child(icon("external", 11., p.muted))
            .on_press(self.click(cx, move |s, _, _cx| {
                let _ = s.desktop.core.request_host_action(
                    openless_core::HostAction::OpenExternalUrl(url.to_string()),
                );
            }))
    }
    pub(super) fn guide_setup_docs_url(&self) -> &'static str {
        if self.lang.code.starts_with("zh") {
            openless_core::provider_rules::OPENLESS_SETUP_GUIDE_URL_ZH
        } else {
            openless_core::provider_rules::OPENLESS_SETUP_GUIDE_URL_EN
        }
    }
    fn guide_title(&self, id: &str) -> SharedString {
        let key = match id {
            "welcome" => "desktopGuide.title".to_owned(),
            "recognition" if onboarding::multimodal(&self.prefs) => {
                "desktopGuide.omniTitle".to_owned()
            }
            _ => format!("desktopGuide.{id}Title"),
        };
        let name = self.guide.session.name();
        let suffix = if name.is_empty() {
            String::new()
        } else if self.lang.code.starts_with("zh") {
            format!("，{name}")
        } else {
            format!(", {name}")
        };
        let binding = self.lang.shortcut(&self.prefs.dictation_hotkey);
        self.lang.fmt(&key, &[("name", suffix), ("key", binding)])
    }
    fn guide_language(&self, cx: &Context<Self>) -> AnyElement {
        let mut entries = vec![(
            self.t("settings.language.followSystem"),
            self.locale == "system",
        )];
        entries.extend(
            LANGUAGES
                .iter()
                .map(|(id, label)| (SharedString::from(*label), *id == self.locale)),
        );
        let current = entries
            .iter()
            .find(|e| e.1)
            .unwrap_or(&entries[0])
            .0
            .clone();
        self.picker_with_icon(
            "guide-language",
            "globe",
            current,
            entries,
            cx,
            |s, i, _, cx| {
                let code = if i == 0 { "system" } else { LANGUAGES[i - 1].0 };
                s.set_interface(code.into(), s.scale.clone(), cx)
            },
        )
    }
    fn guide_mode(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let mode = onboarding::pipeline(&self.prefs);
        div()
            .flex()
            .flex_row()
            .w_full()
            .gap(dp(8.))
            .rounded(radius::card_sm())
            .bg(p.card)
            .p(dp(8.))
            .children(
                [
                    ("traditional", PipelineMode::Traditional),
                    ("multimodal", PipelineMode::Multimodal),
                ]
                .into_iter()
                .map(|(id, candidate)| {
                    let selected = candidate == mode;
                    col()
                        .id(id)
                        .tab(self.t(&format!("desktopGuide.{id}")), selected)
                        .p(dp(16.))
                        .gap(dp(8.))
                        .rounded(radius::inner(radius::CARD_SM, 8.))
                        .cursor_pointer()
                        .w_0()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .when_else(
                            selected,
                            |d| d.bg(p.bg).shadow_sm(),
                            |d| d.hover(move |s| s.bg(p.surface)),
                        )
                        .child(
                            row()
                                .gap(dp(6.))
                                .min_h(dp(22.))
                                .child(
                                    paragraph(self.t(&format!("desktopGuide.{id}")), 14., p.ink)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .flex_1(),
                                )
                                .child(
                                    row()
                                        .size(dp(15.))
                                        .justify_center()
                                        .flex_shrink_0()
                                        .when(selected, |d| d.child(icon("check", 15., p.blue))),
                                ),
                        )
                        .child(paragraph(
                            self.t(&format!("desktopGuide.{id}Hint")),
                            12.,
                            p.muted,
                        ))
                        .on_press(self.click(cx, move |s, _, cx| {
                            s.edit_many(onboarding::pipeline_edits(candidate), cx)
                        }))
                }),
            )
    }
    fn guide_tutorial(
        &mut self,
        id: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Div, AnyElement) {
        let p = self.p;
        let page = MANIFEST.pages.iter().find(|v| v["id"] == id).unwrap();
        let key = page["video"].as_str().unwrap();
        if self
            .guide
            .video
            .as_ref()
            .is_none_or(|video| video.read(cx).key != key)
        {
            let platform = self.desktop.platform.clone();
            let video = cx.new(|cx| video::Video::new(key, platform, w, cx));
            cx.subscribe(&video, |s, _, ev: &video::Expanded, cx| {
                s.guide.video_origin = Some(ev.0);
                cx.notify();
            })
            .detach();
            self.guide.video = Some(video)
        }
        let dictate = self.lang.shortcut(&self.prefs.dictation_hotkey);
        let selection = self
            .prefs
            .selection_polish_hotkey
            .as_ref()
            .filter(|value| !value.is_unassigned())
            .map(|v| self.lang.shortcut(v));
        let usage = match self.prefs.hotkey.mode {
            HotkeyMode::Hold => "hotkey.usageHold",
            HotkeyMode::Auto => "hotkey.usageAuto",
            _ => "hotkey.usageToggle",
        };
        let mut points = col().gap(dp(15.));
        for item in page["points"].as_array().unwrap() {
            if item["when"] == "selectionKey" && selection.is_none() {
                continue;
            }
            let label = if item["label"] == "usageHint" {
                self.lang.fmt(usage, &[("trigger", dictate.clone())])
            } else {
                let binding = if item["params"]["key"] == "selectionKey" {
                    selection.clone().unwrap_or_default()
                } else {
                    dictate.clone()
                };
                let path = format!(
                    "{} → {}",
                    self.t("nav.group.style"),
                    self.t("appStyles.title")
                );
                self.lang.fmt(
                    item["textKey"].as_str().unwrap(),
                    &[("key", binding), ("path", path)],
                )
            };
            let symbol = match item["icon"].as_str().unwrap_or("text") {
                "clipboardPlus" => "paper",
                key => key,
            };
            points = points.child(
                row()
                    .items_start()
                    .gap(dp(11.))
                    .child(div().pt(dp(4.)).child(icon(symbol, 16., p.text)))
                    .child(
                        paragraph(label, 14., p.secondary)
                            .line_height(dp(24.))
                            .flex_1(),
                    ),
            )
        }
        let video = self.guide.video.as_ref().unwrap().clone();
        let expanded = video.read(cx).expanded;
        let width = (self.size.width - 104.).clamp(360., 920.) * 0.56;
        let slot = if expanded {
            div()
                .w(dp(width))
                .h(dp(width * 0.65))
                .flex_shrink_0()
                .rounded(radius::xl())
                .bg(Hsla::from(rgb(0x111114)))
                .into_any_element()
        } else {
            div()
                .w(dp(width))
                .h(dp(width * 0.65))
                .flex_shrink_0()
                .child(video)
                .into_any_element()
        };
        (points, slot)
    }
    fn guide_detail(&mut self, current: GuideStep, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.p;
        let step = current.id();
        let title = self.guide_title(step);
        let mut main = col().gap(dp(17.)).flex_auto().min_w_0().child(
            paragraph(title, if step == "welcome" { 28. } else { 22. }, p.ink)
                .text_wrap_balance()
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(dp(if step == "welcome" { 38. } else { 32. })),
        );
        if current.is_tutorial() {
            let (points, video) = self.guide_tutorial(step, w, cx);
            let docs_url = view_model::guide_docs_url(self.lang.code.starts_with("zh"), current);
            let docs_btn = self.guide_link_button(
                "guide-tutorial-docs",
                self.t("modal.sections.helpCenter"),
                docs_url,
                cx,
            );
            return row()
                .flex_shrink_0()
                .gap(dp(36.))
                .child(main.child(points).child(row().pt(dp(4.)).child(docs_btn)))
                .child(video);
        }
        let body = match step {
            "welcome" => self.t("desktopGuide.intro"),
            "recognition" if onboarding::multimodal(&self.prefs) => self.t("desktopGuide.omniBody"),
            _ => self.t(&format!("desktopGuide.{step}Body")),
        };
        main = main.child(paragraph(body, 14., p.secondary).line_height(dp(26.)));
        match (current, current.service(&self.prefs)) {
            (GuideStep::Welcome, _) => {
                if self.guide.name.is_none() {
                    let name = self.guide.session.name().to_owned();
                    let input = cx.new(|cx| {
                        InputState::new(w, cx)
                            .default_value(name)
                            .validate(|text, _| text.chars().count() <= GuideSession::NAME_LIMIT)
                            .placeholder(self.t("desktopGuide.name"))
                    });
                    self.guide.name = Some(input);
                }
                let input = self.guide.name.as_ref().unwrap();
                main = main
                    .child(
                        paragraph(self.t("desktopGuide.welcomeBody"), 14., p.secondary)
                            .line_height(dp(26.)),
                    )
                    .child(crate::access::input(
                        div().w_full().child(
                            Input::new(input)
                                .rounded(radius::md())
                                .h(dp(42.))
                                .text_size(dp(14.)),
                        ),
                        input,
                        self.t("desktopGuide.name"),
                        false,
                        false,
                    ))
                    .child(
                        row().child(
                            p.button("restore", self.t("desktopGuide.restoreFromCloud"))
                                .child(icon("cloud", 15., p.text))
                                .on_press(
                                    self.click(cx, |s, _, cx| s.open_setup(Setup::Restore, cx)),
                                ),
                        ),
                    );
            }
            (GuideStep::Microphone | GuideStep::Accessibility, _) => {
                let mic = current == GuideStep::Microphone;
                let target = if mic {
                    PermissionTarget::Microphone
                } else {
                    PermissionTarget::Accessibility
                };
                let title = self.t(if mic {
                    "settings.permissions.micLabel"
                } else if self.desktop.platform.scoped_app_access() {
                    "desktop.appAccessLabel"
                } else {
                    "settings.permissions.accLabel"
                });
                let hint = if mic && self.settings.privacy.microphone == Some(Permission::NoDevice)
                {
                    "desktopGuide.unavailable"
                } else if mic && cfg!(windows) {
                    "desktopGuide.windowsMicrophoneHint"
                } else if mic {
                    "desktopGuide.microphoneHint"
                } else if self.desktop.platform.scoped_app_access() {
                    "desktop.appAccessHint"
                } else {
                    "desktopGuide.accessibilityHint"
                };
                main = main
                    .child(
                        row()
                            .rounded(radius::card())
                            .p(dp(16.))
                            .gap(dp(12.))
                            .bg(p.card)
                            .child(icon(if mic { "mic" } else { "shield" }, 21., p.ink))
                            .child(label(title, 14., p.ink).flex_1())
                            .child(self.permission_controls(target, cx)),
                    )
                    .child(
                        div()
                            .min_h(dp(38.))
                            .child(paragraph(self.t(hint), 12., p.muted)),
                    );
            }
            (GuideStep::Mode, _) => main = main.child(self.guide_mode(cx)),
            (_, Some(service)) => {
                let route = match service {
                    SetupService::Asr => "asr",
                    SetupService::Omni => "omni",
                    SetupService::Polish => "llm",
                };
                let configured = service.ready(&self.services);
                let setup_docs_url = self.guide_setup_docs_url();
                let deepseek_key_label = || -> SharedString {
                    format!(
                        "{} · {}",
                        self.t("settings.providers.presets.deepseek"),
                        self.t("settings.providers.apiKeyLabel")
                    )
                    .into()
                };
                let quick_links = if service == SetupService::Polish {
                    let ark_key_label: SharedString = format!(
                        "{} · {}",
                        self.t("settings.providers.presets.ark"),
                        self.t("settings.providers.apiKeyLabel")
                    )
                    .into();
                    vec![
                        self.guide_link_button(
                            "guide-link-deepseek-llm",
                            deepseek_key_label(),
                            openless_core::provider_rules::DEEPSEEK_API_KEYS_URL,
                            cx,
                        ),
                        self.guide_link_button(
                            "guide-link-ark",
                            ark_key_label,
                            openless_core::provider_rules::VOLCENGINE_ARK_API_KEYS_URL,
                            cx,
                        ),
                        self.guide_link_button(
                            "guide-link-setup-docs-llm",
                            self.t("modal.sections.helpCenter"),
                            setup_docs_url,
                            cx,
                        ),
                    ]
                } else if service == SetupService::Omni {
                    vec![self.guide_link_button(
                        "guide-link-setup-docs-omni",
                        self.t("modal.sections.helpCenter"),
                        setup_docs_url,
                        cx,
                    )]
                } else {
                    vec![
                        self.guide_link_button(
                            "guide-link-volcengine",
                            self.t("settings.providers.volcengineApiKeyConsole"),
                            openless_core::provider_rules::VOLCENGINE_SPEECH_API_KEYS_URL,
                            cx,
                        ),
                        self.guide_link_button(
                            "guide-link-deepseek-asr",
                            deepseek_key_label(),
                            openless_core::provider_rules::DEEPSEEK_API_KEYS_URL,
                            cx,
                        ),
                        self.guide_link_button(
                            "guide-link-setup-docs-asr",
                            self.t("modal.sections.helpCenter"),
                            setup_docs_url,
                            cx,
                        ),
                    ]
                };
                let status_text = if configured {
                    service
                        .configured_provider(&self.services)
                        .and_then(|id| {
                            self.lang
                                .find(&format!("settings.providers.presets.{id}"))
                                .or_else(|| Some(SharedString::from(id.to_owned())))
                        })
                        .unwrap_or_else(|| self.t("desktopGuide.configured"))
                } else {
                    self.t("desktopGuide.notConfigured")
                };
                main = main
                    .child(
                        row()
                            .rounded(radius::card())
                            .bg(p.card)
                            .p(dp(16.))
                            .gap(dp(12.))
                            .child(icon("cloud", 18., p.muted))
                            .child(row().flex_1().min_w_0().gap(dp(8.)).map(|d| {
                                if configured {
                                    d.child(
                                        crate::ui::UiBadge::new(p, status_text)
                                            .tone(crate::ui::StatusTone::Success)
                                            .icon("check"),
                                    )
                                } else {
                                    d.child(paragraph(status_text, 14., p.text).flex_1())
                                }
                            }))
                            .child({
                                let label_text = self.t(if configured {
                                    "desktopGuide.edit"
                                } else {
                                    "desktopGuide.configure"
                                });
                                p.morph(
                                    SharedString::from(format!("guide-configure-morph-{route}")),
                                    p.control("configure")
                                        .bg(p.surface)
                                        .named(label_text.clone())
                                        .on_press(self.click(cx, move |s, _, cx| {
                                            s.open_setup(Setup::Model(route), cx)
                                        })),
                                    label_text,
                                    p.text,
                                )
                            }),
                    )
                    .child(row().flex_wrap().gap(dp(8.)).children(quick_links));
            }
            (GuideStep::Shortcut, _) => {
                let active = self.lang.shortcut(&self.prefs.dictation_hotkey);
                main = main
                    .child(
                        row()
                            .gap(dp(12.))
                            .p(dp(16.))
                            .bg(p.card)
                            .rounded(radius::card())
                            .child(icon("keyboard", 21., p.ink))
                            .child(
                                label(self.t("settings.shortcuts.startStop"), 14., p.text).flex_1(),
                            )
                            .child({
                                let choose_label: SharedString = if active.is_empty() {
                                    self.t("uiRefinement.unassigned")
                                } else {
                                    active.into()
                                };
                                p.morph(
                                    "guide-choose-morph",
                                    p.control("choose")
                                        .bg(p.bg)
                                        .named(choose_label.clone())
                                        .on_press(
                                            self.click(cx, |s, w, cx| s.record_shortcut(w, cx)),
                                        ),
                                    choose_label,
                                    p.text,
                                )
                            }),
                    )
                    .child(paragraph(
                        self.t(if cfg!(windows) {
                            "desktopGuide.windowsShortcutHint"
                        } else {
                            "desktopGuide.shortcutHint"
                        }),
                        12.,
                        p.muted,
                    ));
            }
            (GuideStep::Finish, _) => {
                let items = self
                    .guide
                    .session
                    .steps(DESKTOP, &self.prefs)
                    .into_iter()
                    .filter(|step| {
                        !matches!(
                            step,
                            GuideStep::Welcome | GuideStep::Mode | GuideStep::Finish
                        ) && !step.is_tutorial()
                    })
                    .map(|step| {
                        let id = step.id();
                        let done = self.guide.session.done(step);
                        row()
                            .id(SharedString::from(format!("guide-finish-item-{id}")))
                            .min_h(dp(42.))
                            .px(dp(8.))
                            .gap(dp(10.))
                            .rounded(radius::sm())
                            .cursor_pointer()
                            .hover(move |s| s.bg(p.surface))
                            .active(move |s| s.bg(p.pressed_bg()))
                            .child(paragraph(self.guide_title(id), 13., p.text).flex_1())
                            .child(self.status_badge(
                                SharedString::from(format!("guide-status-{id}")),
                                self.t(if done {
                                    "desktopGuide.allSet"
                                } else {
                                    "desktopGuide.deferred"
                                }),
                                done,
                            ))
                            .child(icon("chevRight", 13., p.muted))
                            .on_press(self.click(cx, move |s, _, cx| s.guide_jump(id, cx)))
                    });
                let summary = self.group_card("").w(relative(0.49)).children(items);
                if self.guide.session.has_pending() {
                    main = main.child(paragraph(
                        self.t("desktopGuide.finishPending"),
                        13.,
                        p.muted,
                    ));
                }
                main = main.child(row().child(self.guide_link_button(
                    "guide-link-setup-docs-finish",
                    self.t("modal.sections.helpCenter"),
                    self.guide_setup_docs_url(),
                    cx,
                )));
                return row().gap(dp(38.)).child(main).child(summary);
            }
            _ => {}
        }
        main.flex_none()
    }
    pub fn guide_page(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.p;
        let steps = self.guide.session.steps(DESKTOP, &self.prefs);
        let (step_num, step_total) = view_model::step_progress(&steps, self.guide.session.step());
        let index = step_num - 1;
        let current = steps[index];
        let step = current.id();
        let split = current.is_tutorial() || current == GuideStep::Finish;
        let detail = self.guide_detail(current, w, cx);
        let permission = match step {
            "microphone" => Some(self.settings.privacy.microphone),
            "accessibility" => Some(self.settings.privacy.accessibility),
            _ => None,
        };
        let next = match step {
            "welcome" => "desktopGuide.start",
            "microphone" | "accessibility"
                if !permission.flatten().is_some_and(onboarding::permitted) =>
            {
                if step == "accessibility"
                    || cfg!(windows)
                    || matches!(
                        permission.flatten(),
                        Some(Permission::Restricted | Permission::Denied)
                    )
                {
                    "desktopGuide.openPermissions"
                } else {
                    "desktopGuide.authorize"
                }
            }
            "recognition" | "polish" => "desktopGuide.checkConfig",
            "shortcut" => "desktopGuide.keepShortcut",
            "finish" => "desktopGuide.enter",
            _ => "desktopGuide.next",
        };
        let disabled = self.guide_action(current).is_none();
        let actions = row()
            .gap(dp(10.))
            .flex_shrink_0()
            .h(dp(43.))
            .mt(dp(16.))
            .when(index > 0, |d| {
                d.child(
                    p.button("back", self.t("desktopGuide.back"))
                        .bg(p.bg)
                        .on_press(self.click(cx, |s, _, cx| s.guide_move(GuideMove::Back, cx))),
                )
            })
            .child(div().flex_1())
            .child({
                let next_settled = self.t(next);
                let next_name = self.t(if self.guide.checking {
                    "common.loading"
                } else {
                    next
                });
                p.morph(
                    "guide-next-morph",
                    p.solid("next-step", p.ink)
                        .named(next_name)
                        .rounded_full()
                        .when_else(
                            disabled,
                            |d| d.opacity(0.48).cursor_default(),
                            |d| d.on_press(self.click(cx, |s, _, cx| s.continue_guide(cx))),
                        ),
                    next_settled,
                    p.bg,
                )
                .min_w(150.)
                .height(42.)
                .pad_x(18.)
                .busy(self.guide.checking)
            });
        let height = (self.size.height - 330.).clamp(160., 370.);
        let header = row()
            .justify_between()
            .px(dp(32.))
            .pb(dp(12.))
            .pt(dp(if cfg!(windows) { 24. } else { 48. }))
            .flex_shrink_0()
            .child(
                row()
                    .gap(dp(8.))
                    .child(img("app/logo.png").size(dp(28.)).rounded(radius::sm()))
                    .child(label("OpenLess", 17., p.ink).font_weight(FontWeight::SEMIBOLD)),
            )
            .child(
                p.button("skip", self.t("desktopGuide.skipAll"))
                    .bg(p.bg)
                    .on_press(self.click(cx, |s, _, cx| s.leave_guide(false, cx))),
            );
        let progress_track = row()
            .flex_none()
            .gap(dp(6.))
            .children(steps.iter().enumerate().map(|(i, name)| {
                let is_current = *name == current;
                let is_past = i < index;
                div()
                    .bg(if is_current {
                        p.ink
                    } else if is_past {
                        p.secondary
                    } else {
                        p.line
                    })
                    .h(dp(6.))
                    .w(dp(if is_current { 18. } else { 6. }))
                    .rounded_full()
            }))
            .child(
                p.numeric(format!("{step_num} / {step_total}"), 11., p.muted)
                    .w(dp(48.))
                    .pl(dp(6.)),
            );
        let footer = row()
            .px(dp(32.))
            .py(dp(23.))
            .gap(dp(16.))
            .flex_shrink_0()
            .child(row().flex_1().when(!split && step != "welcome", |d| {
                d.child(
                    p.button("later", self.t("desktopGuide.later"))
                        .bg(p.bg)
                        .on_press(self.click(cx, |s, _, cx| s.guide_move(GuideMove::Later, cx))),
                )
            }))
            .child(progress_track)
            .child(row().flex_1().justify_end().child(self.guide_language(cx)));
        col()
            .size_full()
            .bg(p.bg)
            .child(header)
            .child(
                col()
                    .w_full()
                    .flex_1()
                    .px(dp(32.))
                    .justify_center()
                    .items_center()
                    .child(
                        col()
                            .w_full()
                            .max_w(dp(if split { 960. } else { 600. }))
                            .child(
                                crate::ui::OverlayScroll::new(
                                    SharedString::from(format!("guide-{step}")),
                                    p,
                                    col()
                                        .child(div().flex_grow())
                                        .child(self.guide.surface.show(
                                            step,
                                            crate::motion::Effect::Section(self.guide.direction),
                                            detail.flex_shrink_0(),
                                            w,
                                        ))
                                        .child(crate::motion::Disclosure {
                                            id: "guide-step-error".into(),
                                            body: Some(
                                                div()
                                                    .w_full()
                                                    .pt(dp(8.))
                                                    .min_h(dp(28.))
                                                    .flex_shrink_0()
                                                    .when_some(
                                                        self.guide.error.clone(),
                                                        |d, text| {
                                                            d.child(paragraph(text, 13., p.red))
                                                        },
                                                    ),
                                            ),
                                        })
                                        .child(div().flex_grow()),
                                )
                                .h(dp(height)),
                            )
                            .child(actions),
                    ),
            )
            .child(footer)
    }

    pub(crate) fn guide_video_expanded(&self, cx: &App) -> bool {
        self.guide_open()
            && self
                .guide
                .video
                .as_ref()
                .is_some_and(|view| view.read(cx).expanded)
    }

    pub(crate) fn close_guide_video(&mut self, cx: &mut Context<Self>) {
        if let Some(video) = &self.guide.video {
            video.update(cx, |v, cx| {
                v.expanded = false;
                cx.notify();
            });
        }
    }

    pub(crate) fn guide_video_preview_layer(
        &self,
        w: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let view = self.guide.video.as_ref()?;
        if !self.guide_open() || !view.read(cx).expanded {
            return None;
        }
        let p = self.p;
        let layer = &self.motion.preview;
        let max_w = (self.size.width - 72.)
            .min((self.size.height - 96.) / 0.65)
            .max(320.);
        let origin = self.guide.video_origin.unwrap_or_else(|| {
            let vp = w.viewport_size();
            point(vp.width * 0.5, vp.height * 0.5)
        });
        let close = self.motion.preview_close.show(
            ("guide-video-close", view.read(cx).key),
            crate::motion::Effect::PreviewButtons,
            p.tool("close-video-preview", "x", self.t("common.close"))
                .bg(Hsla::from(rgb(0x18181d)).opacity(0.86))
                .text_color(white())
                .on_press(self.click(cx, |s, _, cx| {
                    s.close_guide_video(cx);
                    cx.notify();
                })),
            w,
        );
        let stage = div()
            .id("guide-video-stage")
            .relative()
            .w(dp(max_w))
            .h(dp(max_w * 0.65))
            .occlude()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(view.clone())
            .child(div().absolute().top(dp(12.)).right(dp(12.)).child(close));
        Some(
            row()
                .id("guide-video-backdrop")
                .map(crate::access::modal)
                .absolute()
                .inset_0()
                .size_full()
                .occlude()
                .justify_center()
                .on_click(self.click(cx, |s, _, cx| {
                    s.close_guide_video(cx);
                    cx.notify();
                }))
                .child(layer.scrim(black().opacity(0.72), w))
                .child(layer.panel.show(
                    ("guide-video", view.read(cx).key),
                    crate::motion::Effect::Preview(f32::from(origin.x), f32::from(origin.y)),
                    stage,
                    w,
                ))
                .into_any_element(),
        )
    }
}
