use super::components::{ButtonSize, ButtonVariant, PillSize, PillTone};
use super::{Desktop, Page};
use crate::update_check::{self, UpdateChannel, UpdateCheck};
use gpui::{Context, Div, prelude::*};
use std::time::Duration;

pub(super) fn effective_beta(p: &openless_core::UserPreferences) -> bool {
    if p.update_channel_explicit {
        p.update_channel == openless_core::shared_types::UpdateChannel::Beta
    } else {
        env!("CARGO_PKG_VERSION")
            .to_ascii_lowercase()
            .contains("-beta")
    }
}

#[derive(Default)]
pub(super) struct Checks {
    generation: u64,
    running: Option<UpdateChannel>,
    result: Option<(UpdateChannel, Result<Option<UpdateCheck>, String>)>,
    scheduler: Option<gpui::Task<()>>,
}

impl Desktop {
    pub(super) fn schedule_update_checks(&mut self, cx: &mut Context<Self>) {
        self.updates.scheduler = Some(cx.spawn(async move |view, cx| {
            gpui::Timer::after(Duration::from_secs(8)).await;
            loop {
                if view
                    .update(cx, |view, cx| {
                        let prefs = view.backend.get_preferences();
                        if !view.detached
                            && view.settings.onboarding_completed
                            && prefs.auto_update_check
                        {
                            view.check_version(effective_beta(&prefs), false, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
                gpui::Timer::after(Duration::from_secs(3600)).await;
            }
        }));
    }

    fn check_version(&mut self, beta: bool, explicit: bool, cx: &mut Context<Self>) {
        let channel = if beta {
            UpdateChannel::Beta
        } else {
            UpdateChannel::Stable
        };
        if !explicit && self.updates.running.is_some() {
            return;
        }
        if explicit && self.updates.running == Some(channel) {
            return;
        }
        self.updates.generation = self.updates.generation.wrapping_add(1);
        let generation = self.updates.generation;
        self.updates.running = Some(channel);
        let task = tokio::spawn(async move {
            tokio::time::timeout(Duration::from_secs(20), update_check::check(channel))
                .await
                .map_err(|_| "Update check timed out".to_owned())
                .and_then(|res| res)
        });
        cx.spawn(async move |view, cx| {
            let result = match task.await {
                Ok(res) => res,
                Err(error) => Err(error.to_string()),
            };
            let _ = view.update(cx, |view, cx| {
                if view.updates.generation != generation {
                    return;
                }
                view.updates.running = None;
                let has_newer = matches!(&result, Ok(Some(check)) if check.newer);
                if explicit || has_newer {
                    view.updates.result = Some((channel, result));
                }
                if view.page == Page::Settings && view.section == "about" {
                    cx.notify();
                }
            });
        })
        .detach();
        if self.page == Page::Settings && self.section == "about" {
            cx.notify();
        }
    }

    pub(in crate::desktop) fn update_controls(&self, cx: &Context<Self>) -> Div {
        let mut row = self.row().flex_wrap();
        for (beta, key) in [
            (false, "settings.about.checkStableUpdateBtn"),
            (true, "settings.about.checkBetaUpdateBtn"),
        ] {
            let channel = if beta {
                UpdateChannel::Beta
            } else {
                UpdateChannel::Stable
            };
            let busy = self.updates.running == Some(channel);
            row = row.child(
                self.ol_button(
                    key,
                    self.t(key),
                    ButtonVariant::Secondary,
                    ButtonSize::Sm,
                    cx,
                    move |view, _, cx| view.check_version(beta, true, cx),
                )
                .when(busy, |b| b.opacity(0.5)),
            );
        }
        if self.updates.running.is_some() {
            return row.child(self.pill(
                self.t("settings.about.checkingUpdate"),
                PillTone::Default,
                PillSize::Sm,
            ));
        }
        match &self.updates.result {
            Some((_, Ok(Some(check)))) if check.newer => {
                let release_url = if check.latest.url.is_empty() {
                    update_check::RELEASES_URL.to_owned()
                } else {
                    check.latest.url.clone()
                };
                row.child(self.pill(
                    format!(
                        "{} · {}",
                        self.t("settings.about.updateDialog.available.title"),
                        check.latest.version
                    ),
                    PillTone::Blue,
                    PillSize::Sm,
                ))
                .child(self.ol_button_icon(
                    "open-releases",
                    "external",
                    self.t("settings.about.openReleases"),
                    ButtonVariant::Blue,
                    ButtonSize::Sm,
                    cx,
                    move |_, _, cx| cx.open_url(&release_url),
                ))
            }
            Some((_, Ok(_))) => row.child(self.pill(
                self.t("settings.about.upToDate"),
                PillTone::Ok,
                PillSize::Sm,
            )),
            Some((_, Err(_))) => row.child(self.pill(
                self.t("settings.about.updateError"),
                PillTone::Warn,
                PillSize::Sm,
            )),
            None => row,
        }
    }
}
