use super::*;
use openless_facade::{dictation::Gesture, providers::ChannelTarget};

fn point(u: &Ui, icon: &str, text: String) -> Control {
    u.row(vec![
        u.glyph(icon, 16., u.p.text).style(|l| l.padding[0] = 4.),
        u.text(text, 14., Weight::Regular, u.p.text)
            .line(24.)
            .grow(),
    ])
    .gap(11.)
    .align(Align::Start)
}

impl Desktop {
    pub(super) fn guide_permission(&self, u: &Ui, target: Permission, hint: &str) -> Vec<Control> {
        let title = permission_label(u, target);
        let status = self
            .permissions
            .iter()
            .find(|(kind, _)| *kind == target)
            .map(|(_, v)| *v);
        let action = match status {
            Some(PermissionStatus::Granted) => u.passive(
                u.t("settings.permissions.granted"),
                Kind::Tag(Tone::Success),
            ),
            Some(PermissionStatus::NotRequired) => u.passive(
                u.t("settings.permissions.notApplicable"),
                Kind::Tag(Tone::Neutral),
            ),
            Some(PermissionStatus::Restricted) => {
                u.passive(u.t("settings.permissions.denied"), Kind::Tag(Tone::Danger))
            }
            Some(PermissionStatus::Denied | PermissionStatus::PromptRequired) | None => {
                let enabled = self.guide.state.as_ref().is_some_and(|state| {
                    state.action == GuideAction::Authorize(target) && !state.pending
                });
                u.button(
                    "settings.permissions.grant",
                    Button::Secondary,
                    Self::continue_guide,
                )
                .active_if(enabled)
            }
        };
        let icon = if target == Permission::Microphone {
            "mic"
        } else {
            "shield"
        };
        let title = u.text(u.t(title), 14., Weight::Medium, u.p.ink).grow();
        let row = u
            .row(vec![
                u.glyph(icon, 21., u.p.ink)
                    .named(u.t(permission_label(u, target))),
                title,
                action,
            ])
            .gap(12.);
        vec![
            u.card(vec![row]).pad(16., 16.),
            u.hint(hint).style(|l| l.min_height = Some(38.)),
        ]
    }
    pub(super) fn guide_help(&self, u: &Ui) -> Control {
        u.tap(
            "setup-docs",
            u.t("modal.sections.helpCenter"),
            icon_kind("help", false, false),
            |d| d.effects.push(Effect::OpenLink(crate::Link::Documentation)),
        )
    }
    pub(super) fn guide_links(&self, u: &Ui, role: ProviderRole) -> Control {
        let keys = |provider: &'static str, label: String| {
            u.tap(
                ("console", provider),
                label,
                icon_kind("external", false, false),
                move |d| {
                    d.effects.push(Effect::OpenLink(crate::Link::KeyConsole(
                        provider.to_owned(),
                    )))
                },
            )
        };
        let api = |service: &str| [u.t(service), u.t("settings.providers.apiKeyLabel")].join(" · ");
        let mut links = vec![];
        if role != ProviderRole::Omni {
            if role == ProviderRole::Asr {
                links.push(keys(
                    "volcengine",
                    u.t("settings.providers.volcengineApiKeyConsole"),
                ));
            }
            links.push(keys("deepseek", api("settings.providers.presets.deepseek")));
            if role == ProviderRole::LanguageModel {
                links.push(keys("ark", api("settings.providers.presets.ark")))
            }
        }
        links.push(self.guide_help(u));
        u.row(links).wrap().gap(8.)
    }
    pub(super) fn service_summary(
        &self,
        u: &Ui,
        id: Option<ChannelId>,
        role: ProviderRole,
    ) -> Control {
        let channel = self
            .providers
            .as_ref()
            .and_then(|p| p.configuration.channels.iter().find(|c| Some(c.id) == id));
        let configured = channel.is_some();
        let name = channel
            .map(|c| match &c.target {
                ChannelTarget::Cloud(cloud) => self.provider_title(&cloud.service.0, c.role),
                ChannelTarget::LocalAsr { .. } => c.name.clone(),
            })
            .unwrap_or_else(|| u.t("desktopGuide.notConfigured"));
        let status = if configured {
            u.passive(name, Kind::Tag(Tone::Success))
        } else {
            u.text(name, 14., Weight::Regular, u.p.text)
        };
        let link = if configured {
            "desktopGuide.edit"
        } else {
            "desktopGuide.configure"
        };
        u.card(vec![
            u.row(vec![
                u.glyph("cloud", 18., u.p.muted),
                u.row(vec![status]).grow(),
                u.button(link, Button::Secondary, move |d| d.channel_dialog(id, role)),
            ])
            .gap(12.),
        ])
        .pad(16., 16.)
    }
    pub(super) fn lesson_points(&self, u: &Ui, current: GuideStep) -> Control {
        let mut rows = vec![];
        let dictate = self.shortcut_label(u, HotkeyAction::Dictation);
        let pattern = |key: &str, text: String| u.fmt(key, &[("key", text)]);
        match current {
            GuideStep::TutorialShortcut => {
                if let Some(shortcut) = self.bound_shortcut(HotkeyAction::Dictation) {
                    let key = match shortcut.gesture {
                        Gesture::Hold => "hotkey.usageHold",
                        Gesture::Toggle => "hotkey.usageToggle",
                        Gesture::DoubleTap => "settings.recording.doubleTap",
                    };
                    rows.push(point(u, "keyboard", u.fmt(key, &[("trigger", dictate)])));
                }
                rows.push(point(
                    u,
                    "sparkles",
                    u.t("desktopGuide.tutorialShortcutBody"),
                ));
            }
            GuideStep::TutorialAdvanced => {
                if self.bound_shortcut(HotkeyAction::SelectionPolish).is_some() {
                    rows.push(point(
                        u,
                        "textSelect",
                        pattern(
                            "desktopGuide.tutorialAdvancedSelection",
                            self.shortcut_label(u, HotkeyAction::SelectionPolish),
                        ),
                    ));
                }
                let path = [u.t("nav.group.style"), u.t("appStyles.title")].join(" → ");
                rows.push(point(
                    u,
                    "sparkles",
                    u.fmt("desktopGuide.tutorialAdvancedAutoStyle", &[("path", path)]),
                ));
            }
            GuideStep::TutorialMaterials => {
                rows.push(point(u, "paper", u.t("desktopGuide.tutorialMaterialsBody")));
                if self.bound_shortcut(HotkeyAction::Dictation).is_some() {
                    rows.push(point(
                        u,
                        "repeat",
                        pattern("desktopGuide.tutorialMaterialsContinuous", dictate),
                    ));
                }
            }
            _ => {}
        }
        u.col(rows).gap(15.)
    }
}
