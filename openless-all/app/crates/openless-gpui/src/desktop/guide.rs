use super::{Desktop, Page};
use crate::locale::LANGUAGES;
use gpui::{Context, Div, FontWeight, Window, div, prelude::*, px};
use gpui_component::input::Input;
use openless_core::PermissionState;

const STEPS: &[&str] = &[
    "welcome",
    "microphone",
    "accessibility",
    "recognition",
    "polish",
    "shortcut",
    "tutorialShortcut",
    "tutorialAdvanced",
    "tutorialMaterials",
    "finish",
];

impl Desktop {
    pub(super) fn setup_name(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |state, cx| {
            state.set_value(self.settings.onboarding_name.clone(), window, cx);
        });
    }

    fn save_guide(
        &mut self,
        step: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let name = self.input.read(cx).value().trim().to_owned();
        self.preference(window, cx, |prefs| {
            prefs.onboarding_step = step.map(str::to_owned);
            prefs.onboarding_completed = step.is_none();
            prefs.onboarding_name = name;
        })
    }

    pub(super) fn finish_guide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.save_guide(None, window, cx) {
            self.navigate(Page::Overview, window, cx);
        }
    }

    pub(super) fn permission_controls(&self, cx: &Context<Self>) -> Div {
        let mut panel = div().flex().flex_col().gap_2();
        for (key, granted, microphone) in [
            ("onboarding.micTitle", self.data.mic, true),
            (
                "onboarding.accessibilityTitle",
                self.data.accessibility,
                false,
            ),
        ] {
            if !microphone && !cfg!(target_os = "macos") {
                continue;
            }
            let label = match granted {
                Some(PermissionState::Granted) => "onboarding.actionGranted",
                Some(PermissionState::Unsupported) => "onboarding.actionNotApplicable",
                Some(PermissionState::NoDevice) => "desktopGuide.unavailable",
                _ => "onboarding.actionGrant",
            };
            let mut row = self.row().child(div().flex_1().child(self.t(key)));
            if label == "onboarding.actionGrant" {
                row = row.child(
                    self.button(key, self.t(label), cx, move |view, _, cx| {
                        let backend = view.backend.clone();
                        view.perform(cx, async move {
                            let platform = &backend.services().platform;
                            if microphone {
                                platform.request_microphone_permission().await?;
                            } else {
                                platform.request_accessibility_permission().await?;
                            }
                            Ok(())
                        });
                    })
                    .bg(self.colors.muted),
                );
            } else {
                row = row.child(self.label(self.t(label)));
            }
            panel = panel.child(row);
        }
        panel.child(self.button(
            "refresh-permissions",
            self.t("desktopGuide.recheck"),
            cx,
            |view, _, cx| view.reload(cx),
        ))
    }

    pub(super) fn guide(&self, cx: &Context<Self>) -> Div {
        let steps: Vec<_> = STEPS
            .iter()
            .copied()
            .filter(|step| cfg!(target_os = "macos") || *step != "accessibility")
            .collect();
        let index = steps
            .iter()
            .position(|step| Some(*step) == self.settings.onboarding_step.as_deref())
            .unwrap_or_default();
        let step = steps[index];
        let previous = index.checked_sub(1).map(|previous| steps[previous]);
        let next = steps.get(index + 1).copied();
        let title = if step == "welcome" {
            self.t("desktopGuide.title")
        } else {
            self.t(&format!("desktopGuide.{step}Title"))
        };
        let mut card = div()
            .flex()
            .flex_col()
            .w(px(646.))
            .max_w_full()
            .gap_5()
            .child(
                div()
                    .text_size(px(30.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .mb_2()
                    .child(title),
            );
        match step {
            "welcome" => {
                card = card
                    .child(self.t("desktopGuide.intro"))
                    .child(self.t("desktopGuide.welcomeBody"))
                    .child(self.label(self.t("desktopGuide.name")))
                    .child(Input::new(&self.input))
                    .child(
                        self.row().child(
                            self.button(
                                "restore",
                                self.t("cloudSync.restore"),
                                cx,
                                |view, window, cx| {
                                    if view.save_guide(Some("welcome"), window, cx) {
                                        view.navigate(Page::Sync, window, cx);
                                    }
                                },
                            )
                            .border_1()
                            .border_color(self.colors.line),
                        ),
                    );
            }
            "microphone" | "accessibility" => {
                card = card
                    .child(self.t(&format!("desktopGuide.{step}Body")))
                    .child(self.permission_controls(cx));
            }
            "recognition" | "polish" => {
                card = card
                    .child(self.t(&format!("desktopGuide.{step}Body")))
                    .child(self.link("configure", "desktopGuide.configure", Page::Services, cx));
            }
            "shortcut" | "tutorialShortcut" => {
                let key = self.backend.get_preferences().dictation_hotkey;
                let label = key
                    .modifiers
                    .into_iter()
                    .chain([key.primary])
                    .collect::<Vec<_>>()
                    .join(" + ");
                card = card
                    .child(
                        self.t(&format!("desktopGuide.{step}Body"))
                            .replace("{{shortcut}}", &label),
                    )
                    .child(self.card().child(label));
            }
            "tutorialAdvanced" => {
                card = card
                    .child(self.t("desktopGuide.tutorialAdvancedSelection"))
                    .child(self.t("desktopGuide.tutorialAdvancedAutoStyle"));
            }
            _ => card = card.child(self.t(&format!("desktopGuide.{step}Body"))),
        }
        if let Some(notice) = &self.notice {
            card = card.child(self.label(notice.clone()));
        }
        let label = self.t(match step {
            "welcome" => "desktopGuide.start",
            "finish" => "desktopGuide.enter",
            _ => "desktopGuide.next",
        });
        card = card.child(
            self.row()
                .mt_5()
                .when_some(previous, |row, previous| {
                    row.child(self.button(
                        "previous",
                        self.t("desktopGuide.back"),
                        cx,
                        move |view, window, cx| {
                            view.save_guide(Some(previous), window, cx);
                        },
                    ))
                })
                .child(div().flex_1())
                .child(
                    self.button("next", label, cx, move |view, window, cx| {
                        if let Some(next) = next {
                            view.save_guide(Some(next), window, cx);
                        } else {
                            view.finish_guide(window, cx);
                        }
                    })
                    .px_5()
                    .py_3()
                    .bg(self.colors.ink)
                    .text_color(self.colors.surface),
                ),
        );
        let mut languages = self.row().flex_wrap().justify_center();
        for (code, name) in LANGUAGES {
            languages = languages.child(
                self.button(code, name, cx, move |view, window, cx| {
                    view.preference(window, cx, |settings| settings.locale = code.into());
                })
                .when(code == self.settings.locale, |button| {
                    button.bg(self.colors.muted)
                }),
            );
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .px_8()
            .py_5()
            .gap_3()
            .bg(self.colors.surface)
            .text_color(self.colors.ink)
            .child(
                self.row()
                    .justify_between()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("OpenLess"))
                    .child(self.button(
                        "skip",
                        self.t("desktopGuide.skipAll"),
                        cx,
                        Self::finish_guide,
                    )),
            )
            .child(
                div()
                    .id("guide")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .flex()
                            .min_h_full()
                            .items_center()
                            .justify_center()
                            .child(card),
                    ),
            )
            .child(languages)
    }
}
