use super::*;
use std::time::Duration;

#[derive(Default)]
pub(super) struct Prompt {
    due: bool,
    suppressed: bool,
    checking: bool,
    invitation: Option<Scope>,
    dismissed: Option<Scope>,
}

fn needs_consent(status: &Status) -> bool {
    status.enabled && status.consent_version.as_deref() != Some(CONSENT_VERSION)
}

impl Workspace {
    pub(crate) fn suppress_cloud_prompt(&mut self) {
        self.settings.cloud.prompt.suppressed = true;
    }
    pub(crate) fn schedule_cloud_prompt(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.settings.cloud.prompt;
        if !state.suppressed && !state.due {
            state.due = true;
            cx.notify()
        }
    }
    fn can_offer_cloud(&self, w: &Window) -> bool {
        !self.has_dialog()
            && self.page != Page::Settings
            && !self.guide_open()
            && !self.saving()
            && !self.settings.cloud.busy
            && !self.settings.cloud.external.is_configured()
            && !self.settings.cloud.prompt.suppressed
            && w.is_window_active()
    }
    pub(crate) fn maybe_offer_cloud(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let prompt = &self.settings.cloud.prompt;
        if prompt.checking
            || (!prompt.due && prompt.invitation.is_none())
            || !self.can_offer_cloud(w)
        {
            return;
        }
        if let Some(scope) = self.settings.cloud.prompt.invitation.take()
            && scope
                .check(&self.desktop.core)
                .is_ok_and(|v| !v.enabled && !v.recovery_required)
        {
            let spec = crate::notifications::NotificationSpec::new(
                self.t("cloudSyncE2ee.setupPromptTitle"),
                self.t("cloudSyncE2ee.setupPromptBody"),
                crate::notifications::NotifKind::Sync,
            )
            .key("cloud-sync-setup")
            .action(crate::notifications::NotifAction::secondary(
                self.t("cloudSyncE2ee.setupPromptLater"),
                std::rc::Rc::new(|_, _, _| {}),
            ))
            .action(crate::notifications::NotifAction::primary(
                self.t("cloudSyncE2ee.setupPromptOpen"),
                std::rc::Rc::new(|s, _, cx| s.open_settings("cloudServices", "", cx)),
            ));
            self.notify(spec, cx);
            return;
        }
        self.settings.cloud.prompt.checking = true;
        self.settings.cloud.prompt.due = false;
        cx.spawn_in(w, async move |view, cx| {
            Timer::after(Duration::from_millis(300)).await;
            let Ok(Some((core, scope))) = view.update_in(cx, |s, w, cx| {
                let prompt = &mut s.settings.cloud.prompt;
                prompt.checking = false;
                if !s.can_offer_cloud(w) {
                    s.settings.cloud.prompt.due = true;
                    return None;
                }
                let status = s.desktop.core.cloud_sync_e2ee_status().ok()?;
                let scope = Scope::new(&status);
                if needs_consent(&status) {
                    if s.settings.cloud.prompt.dismissed.as_ref() != Some(&scope) {
                        s.settings.cloud.prompt.dismissed = Some(scope.clone());
                        s.sync_disclosure(Intent::Enable, scope, true, w, cx)
                    }
                    return None;
                }
                if status.enabled || status.recovery_required {
                    return None;
                }
                s.settings.cloud.prompt.checking = true;
                Some((s.desktop.core.clone(), scope))
            }) else {
                return;
            };
            let claimed = matches!(
                tokio::spawn(async move { core.cloud_sync_e2ee_claim_setup_prompt().await }).await,
                Ok(Ok(true))
            );
            let _ = view.update(cx, |s, cx| {
                let state = &mut s.settings.cloud.prompt;
                state.checking = false;
                if claimed {
                    state.invitation = Some(scope)
                }
                if claimed || state.due {
                    cx.notify()
                }
            });
        })
        .detach();
    }
    pub(super) fn sync_disclosure(
        &mut self,
        intent: Intent,
        scope: Scope,
        updated: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.cloud.checked = false;
        self.dialog(
            crate::actions::DialogSpec::new(
                self.t(if updated {
                    "syncDisclosure.updatedTitle"
                } else {
                    "syncDisclosure.firstTimeTitle"
                }),
                if updated {
                    self.t("syncDisclosure.updatedDescription")
                } else {
                    SharedString::default()
                },
                self.t(if updated {
                    "syncDisclosure.confirm"
                } else {
                    "syncDisclosure.firstTimeConfirm"
                }),
            ),
            w,
            cx,
            move |s, _, _, cx| {
                if s.settings.cloud.checked {
                    s.cloud_operation(Operation::Prepare(intent), scope.clone(), cx)
                }
            },
        );
        self.dialog_content(move |s, cx| {
            let p = s.p;
            let sections = (0..).map_while(|i| {
                let title = s.lang.find(&format!("syncDisclosure.sections.{i}.title"))?;
                let body = s.t(&format!("syncDisclosure.sections.{i}.body"));
                Some(
                    col()
                        .gap(dp(5.))
                        .flex_shrink_0()
                        .child(
                            paragraph(title, 14., p.ink)
                                .text_wrap_balance()
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(
                            paragraph(body, 13., p.secondary)
                                .max_w(Palette::prose_max_w(13., 40.)),
                        ),
                )
            });
            col()
                .gap(dp(12.))
                .flex_shrink_0()
                .child(
                    paragraph(s.t("syncDisclosure.apiKeyNotice"), 14., p.ink)
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    paragraph(s.t("syncDisclosure.apiProviderUse"), 13., p.secondary)
                        .max_w(Palette::prose_max_w(13., 40.)),
                )
                .child(
                    paragraph(s.t("syncDisclosure.intro"), 13., p.secondary)
                        .max_w(Palette::prose_max_w(13., 40.)),
                )
                .child(p.numeric(CONSENT_VERSION, 12., p.muted))
                .children(sections)
                .child(
                    paragraph(s.t("syncDisclosure.draftBoundary"), 13., p.secondary)
                        .max_w(Palette::prose_max_w(13., 40.)),
                )
                .child(
                    paragraph(
                        s.t(if updated {
                            "syncDisclosure.cancelHint"
                        } else {
                            "syncDisclosure.firstTimeCancelHint"
                        }),
                        13.,
                        p.secondary,
                    )
                    .max_w(Palette::prose_max_w(13., 40.)),
                )
                .child(s.review_check(
                    if updated {
                        "syncDisclosure.checkbox"
                    } else {
                        "syncDisclosure.firstTimeCheckbox"
                    },
                    cx,
                ))
        });
        self.dialog_dismiss_label(self.t("syncDisclosure.cancel"));
        self.dialog_options(580., false, false)
    }
}
