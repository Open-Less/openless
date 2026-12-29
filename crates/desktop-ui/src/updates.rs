use crate::{shell::Workspace, widgets::*};
use futures_util::future::BoxFuture;
use gpui::{prelude::*, *};
use openless_core::shared_types::UpdateChannel;
use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};
use tokio::sync::watch;

pub type Finalize = Box<dyn FnOnce() -> anyhow::Result<()> + Send>;
pub type Progress = watch::Sender<(u64, Option<u64>)>;
pub trait Package: Send + Sync {
    fn prepare(&self, progress: Progress) -> BoxFuture<'static, anyhow::Result<Finalize>>;
}

pub struct Release {
    pub version: String,
    pub notes: String,
    pub package: Option<Arc<dyn Package>>,
}

#[derive(Default)]
pub(crate) struct Updates {
    checking: Option<UpdateChannel>,
    serial: u64,
    offer: Option<(Release, bool, UpdateChannel)>,
    pending_release: Option<(Release, UpdateChannel)>,
    pub(crate) check_error: Option<(SharedString, UpdateChannel)>,
    transfer: Option<(u64, Option<u64>)>,
    current: Option<UpdateChannel>,
}

impl Workspace {
    pub(crate) fn schedule_updates(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |view, cx| {
            Timer::after(Duration::from_secs(4)).await;
            loop {
                if view
                    .update(cx, |s, cx| {
                        if s.prefs.auto_update_check
                            && !s.has_dialog()
                            && !s.guide_open()
                            && s.updates.offer.is_none()
                        {
                            s.check_update(s.update_channel(), true, cx)
                        }
                    })
                    .is_err()
                {
                    break;
                }
                Timer::after(Duration::from_secs(3600)).await;
            }
        })
        .detach();
    }
    pub(crate) fn check_update(
        &mut self,
        channel: UpdateChannel,
        background: bool,
        cx: &mut Context<Self>,
    ) {
        if self.updates.transfer.is_some()
            || (self.updates.checking.is_some()
                && (background || self.updates.checking == Some(channel)))
        {
            return;
        }
        self.updates.serial += 1;
        let serial = self.updates.serial;
        self.updates.checking = Some(channel);
        self.updates.current = None;
        self.updates.check_error = None;
        self.updates.offer = None;
        self.work(
            cx,
            self.desktop.platform.check_release(channel),
            move |s, result, cx| {
                if s.updates.serial != serial {
                    return;
                }
                s.updates.checking = None;
                if background && (!s.prefs.auto_update_check || s.update_channel() != channel) {
                    return;
                }
                match result {
                    Ok(Some(release)) if !background || release.package.is_some() => {
                        if background {
                            s.notify_available_update(release, channel, cx);
                        } else {
                            s.updates.offer = Some((release, false, channel));
                        }
                    }
                    Ok(None) if !background => {
                        s.updates.current = Some(channel);
                        s.resolve_notification("app-update", cx);
                        s.toast_status(
                            s.t("settings.about.upToDate"),
                            crate::toast::ToastTone::Done,
                            cx,
                        );
                        cx.spawn(async move |view, cx| {
                            Timer::after(Duration::from_millis(2500)).await;
                            let _ = view.update(cx, |s, cx| {
                                if s.updates.serial == serial {
                                    s.updates.current = None;
                                    cx.notify()
                                }
                            });
                        })
                        .detach();
                    }
                    Err(_) if !background => {
                        s.updates.check_error =
                            Some((s.t("settings.about.updateError"), channel));
                    }
                    _ => {}
                }
            },
        );
        cx.notify()
    }

    pub(crate) fn notify_available_update(
        &mut self,
        release: Release,
        channel: UpdateChannel,
        cx: &mut Context<Self>,
    ) {
        let current = env!("CARGO_PKG_VERSION");
        let id = if current.contains('-') && channel == UpdateChannel::Stable {
            "stableChannelSwitch"
        } else {
            "available"
        };
        let title = self.t(&format!("settings.about.updateDialog.{id}.title"));
        let body = if release.package.is_some() {
            self.lang.fmt(
                &format!("settings.about.updateDialog.{id}.desc"),
                &[
                    ("version", release.version.clone()),
                    ("currentVersion", current.into()),
                ],
            )
        } else {
            self.lang.fmt(
                "desktop.manualRelease",
                &[("version", release.version.clone())],
            )
        };
        let action_label = self.t(if release.package.is_some() {
            "settings.about.updateDialog.install"
        } else {
            "settings.about.openReleases"
        });
        self.updates.pending_release = Some((release, channel));
        let spec = crate::notifications::NotificationSpec::new(
            title,
            body,
            crate::notifications::NotifKind::Update,
        )
        .key("app-update")
        .decision()
        .action(crate::notifications::NotifAction::primary(
            action_label,
            Rc::new(|s, w, cx| {
                let pending = s.updates.pending_release.as_ref().map(|(rel, ch)| {
                    (
                        Release {
                            version: rel.version.clone(),
                            notes: rel.notes.clone(),
                            package: rel.package.clone(),
                        },
                        *ch,
                    )
                });
                if s.has_dialog() || s.updates.transfer.is_some() {
                    if let Some((rel, ch)) = pending {
                        s.updates.offer = Some((rel, false, ch));
                    }
                    s.toast_status(
                        s.t("desktop.updateBusy"),
                        crate::toast::ToastTone::Warning,
                        cx,
                    );
                    return;
                }
                if let Some((rel, ch)) = pending {
                    s.present_update_dialog(rel, ch, w, cx);
                } else {
                    s.resolve_notification("app-update", cx);
                }
            }),
        ));
        self.notify(spec, cx);
    }
    pub(crate) fn update_button(
        &self,
        channel: UpdateChannel,
        compact: bool,
        cx: &Context<Self>,
    ) -> crate::widgets::MorphButton {
        let p = self.p;
        let beta = channel == UpdateChannel::Beta;
        let checking = self.updates.checking == Some(channel);
        let current = self.updates.current == Some(channel);
        let settled = self.t(if beta {
            "settings.about.checkBetaUpdateBtn"
        } else {
            "settings.about.checkStableUpdateBtn"
        });
        let tip_text = if checking {
            self.t("settings.about.checkingUpdate")
        } else {
            settled.clone()
        };
        let key = if beta { "check-beta" } else { "check-stable" };
        let glyph = if current { "check" } else { "refresh" };
        let icon_color = if current { p.green } else { p.text };
        let shell = p
            .control(key)
            .named(tip_text.clone())
            .when(!beta, |d| d.bg(p.surface))
            .hover_label(tip_text)
            .when(checking, |d| d.opacity(0.65).cursor_default())
            .when(!checking, |d| {
                d.on_press(self.click(cx, move |s, _, cx| s.check_update(channel, false, cx)))
            });
        p.morph((key, usize::from(compact)), shell, settled, p.text)
            .pad_x(11.)
            .leading(glyph, 13., icon_color)
            .compact(compact)
            .busy(checking)
    }
    pub(crate) fn offer_update(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.updates.offer.is_none()
            || self.has_dialog()
            || !w.is_window_active()
            || !self.can_restart()
        {
            return;
        }
        let Some((release, background, channel)) = self.updates.offer.take() else {
            return;
        };
        if background && (!self.prefs.auto_update_check || self.update_channel() != channel) {
            return;
        }
        self.present_update_dialog(release, channel, w, cx);
    }

    fn present_update_dialog(
        &mut self,
        release: Release,
        channel: UpdateChannel,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = env!("CARGO_PKG_VERSION");
        let id = if current.contains('-') && channel == UpdateChannel::Stable {
            "stableChannelSwitch"
        } else {
            "available"
        };
        let message = if release.package.is_some() {
            self.lang.fmt(
                &format!("settings.about.updateDialog.{id}.desc"),
                &[
                    ("version", release.version.clone()),
                    ("currentVersion", current.into()),
                ],
            )
        } else {
            self.lang.fmt(
                "desktop.manualRelease",
                &[("version", release.version.clone())],
            )
        };
        let title = self.t(&format!("settings.about.updateDialog.{id}.title"));
        let action = self.t(if release.package.is_some() {
            "settings.about.updateDialog.install"
        } else {
            "settings.about.openReleases"
        });
        let notes = release.notes;
        self.dialog(
            crate::actions::DialogSpec::new(title, message, action),
            w,
            cx,
            move |s, _, w, cx| {
            if let Some(package) = &release.package {
                s.stage_update(package.clone(), release.version.clone(), w, cx)
            } else {
                cx.open_url("https://github.com/Open-Less/openless/releases");
                s.updates.pending_release = None;
                s.resolve_notification("app-update", cx);
                s.confirmed(cx)
            }
        });
        self.dialog_content(move |s, _| {
            if let Some((bytes, total)) = s.updates.transfer {
                let downloaded = format!("{:.1}\u{00A0}MiB", bytes as f64 / 1048576.);
                let percent = total.map(|t| (bytes as f64 / t.max(1) as f64).min(1.) as f32);
                let message = if let (Some(t), Some(f)) = (total, percent) {
                    s.lang.fmt(
                        "settings.about.updateDialog.progress",
                        &[
                            ("progress", format!("{:.0}", f * 100.)),
                            ("downloaded", downloaded),
                            ("total", format!("{:.1}\u{00A0}MiB", t as f64 / 1048576.)),
                        ],
                    )
                } else {
                    s.lang.fmt(
                        "settings.about.updateDialog.progressUnknown",
                        &[("downloaded", downloaded)],
                    )
                };
                return col()
                    .gap(dp(9.))
                    .child(label(
                        s.t("settings.about.updateDialog.downloading.title"),
                        13.,
                        s.p.ink,
                    ))
                    .child(
                        div()
                            .w_full()
                            .h(dp(6.))
                            .rounded_full()
                            .bg(s.p.line)
                            .child(
                                div()
                                    .rounded_full()
                                    .h_full()
                                    .w(relative(percent.unwrap_or(0.)))
                                    .bg(s.p.ink),
                            ),
                    )
                    .child(s.p.numeric(message, 12., s.p.secondary));
            }
            col().when(!notes.is_empty(), |d| {
                d.child(paragraph(notes.clone(), 13., s.p.secondary))
            })
        });
        self.dialog_options(510., false, true)
    }
    fn stage_update(
        &mut self,
        package: Arc<dyn Package>,
        version: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_restart() {
            return self.problem(self.t("desktop.updateBusy"), cx);
        }
        self.dialog_busy(true);
        self.updates.transfer = Some((0, None));
        let (tx, mut rx) = watch::channel((0, None));
        let id = self.modal_id();
        cx.spawn(async move |view, cx| {
            while rx.changed().await.is_ok() {
                let status = *rx.borrow_and_update();
                if view
                    .update(cx, |s, cx| {
                        if s.modal_id() == id && s.updates.transfer.is_some() {
                            s.updates.transfer = Some(status);
                            cx.notify()
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let handle = tokio::spawn(package.prepare(tx));
        cx.spawn_in(w, async move |view, cx| {
            let result = handle.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = view.update_in(cx, |s, w, cx| {
                s.updates.transfer = None;
                if !s.has_dialog() || s.modal_id() != id {
                    return;
                }
                match result {
                    Err(_) => s.problem(s.t("settings.about.updateError"), cx),
                    Ok(finalize) => s.update_ready(version, finalize, w, cx),
                }
            });
        })
        .detach();
        cx.notify()
    }
    fn update_ready(
        &mut self,
        version: String,
        finalize: Finalize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.updates.pending_release = None;
        self.resolve_notification("app-update", cx);
        let action = Rc::new(RefCell::new(Some(finalize)));
        let ready_title = self.t("settings.about.updateDialog.downloaded.title");
        let ready_body = self
            .lang
            .fmt("desktop.updatePrepared", &[("version", version)]);
        let restart_label = self.t("settings.about.updateDialog.restartNow");
        let notif_spec = update_ready_notification_spec(
            ready_title.clone(),
            ready_body.clone(),
            restart_label.clone(),
            action.clone(),
        );
        self.dialog(
            crate::actions::DialogSpec::new(ready_title, ready_body, restart_label),
            w,
            cx,
            move |s, _, _, cx| {
                if !s.can_restart() {
                    return s.problem(s.t("desktop.updateBusy"), cx);
                }
                let Some(finish) = action.borrow_mut().take() else {
                    return;
                };
                match finish() {
                    Ok(()) => {
                        s.resolve_notification("app-update-ready", cx);
                        s.confirmed(cx);
                        #[cfg(target_os = "macos")]
                        cx.restart();
                        #[cfg(windows)]
                        cx.quit();
                    }
                    Err(_) => {
                        s.problem(s.t("settings.about.updateError"), cx);
                        s.dialog_options(450., false, false)
                    }
                }
            },
        );
        self.dialog_options(450., false, true);
        // Keep a persistent reminder in the notification inbox if user postpones restart.
        self.notify(notif_spec, cx);
    }
}

fn update_ready_notification_spec(
    ready_title: SharedString,
    ready_body: SharedString,
    restart_label: SharedString,
    notif_action: Rc<RefCell<Option<Finalize>>>,
) -> crate::notifications::NotificationSpec {
    let title = ready_title.clone();
    let body = ready_body.clone();
    let label = restart_label.clone();
    let cb_action = notif_action.clone();
    crate::notifications::NotificationSpec::new(
        ready_title,
        ready_body,
        crate::notifications::NotifKind::Update,
    )
    .key("app-update-ready")
    .decision()
    .action(crate::notifications::NotifAction::primary(
        restart_label,
        Rc::new(move |s, w, cx| {
            if !s.can_restart() || s.has_dialog() || s.has_unsaved_style_draft() {
                if s.style_editor_dirty() && !s.has_dialog() {
                    s.close_style_editor(false, w, cx);
                } else {
                    s.toast_status(
                        s.t("desktop.updateBusy"),
                        crate::toast::ToastTone::Warning,
                        cx,
                    );
                }
                // invoke_action already dismissed this card before running the
                // callback; re-push the full actionable spec (deduped by key)
                // so both the reminder and its restart button survive while busy.
                s.notify(
                    update_ready_notification_spec(
                        title.clone(),
                        body.clone(),
                        label.clone(),
                        cb_action.clone(),
                    ),
                    cx,
                );
                return;
            }
            let Some(finish) = cb_action.borrow_mut().take() else {
                s.resolve_notification("app-update-ready", cx);
                return;
            };
            match finish() {
                Ok(()) => {
                    s.resolve_notification("app-update-ready", cx);
                    #[cfg(target_os = "macos")]
                    cx.restart();
                    #[cfg(windows)]
                    cx.quit();
                }
                Err(_) => {
                    s.resolve_notification("app-update-ready", cx);
                    s.toast_status(
                        s.t("settings.about.updateError"),
                        crate::toast::ToastTone::Error,
                        cx,
                    );
                }
            }
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::{Finalize, update_ready_notification_spec};
    use std::{
        cell::RefCell,
        rc::Rc,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
    };

    #[test]
    fn update_ready_notification_spec_attaches_restart_action() {
        let called = Arc::new(AtomicBool::new(false));
        let called_clone = called.clone();
        let finalize: Finalize = Box::new(move || {
            called_clone.store(true, Ordering::SeqCst);
            Ok(())
        });
        let action = Rc::new(RefCell::new(Some(finalize)));
        let spec = update_ready_notification_spec(
            "Ready".into(),
            "Prepared".into(),
            "Restart".into(),
            action.clone(),
        );
        assert_eq!(
            spec.dedup_key.as_ref().map(|k| k.as_ref()),
            Some("app-update-ready")
        );
        assert!(spec.needs_decision);
        assert_eq!(spec.actions.len(), 1);
        assert_eq!(spec.actions[0].label.as_ref(), "Restart");
        assert!(spec.actions[0].primary);
        assert!(action.borrow().is_some());
        assert!(!called.load(Ordering::SeqCst));
    }
}
