use super::*;
use openless_core::{SherpaLibrary, SherpaPhase as Phase, SherpaStatus};
use std::sync::Arc;

pub(in crate::settings) struct Support {
    api: Arc<dyn SherpaLibrary>,
    status: SherpaStatus,
    _watch: Task<()>,
}

impl Workspace {
    pub(super) fn watch_library(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.desktop.core.services().local_asr.sherpa_library() else {
            return;
        };
        let mut updates = api.subscribe();
        let status = updates.borrow_and_update().clone();
        let watch = cx.spawn(async move |view, cx| {
            while updates.changed().await.is_ok() {
                let next = updates.borrow_and_update().clone();
                if view
                    .update(cx, |s, cx| {
                        let refresh_models = if let Some(support) = &mut s.settings.models.support
                            && next.revision > support.status.revision
                        {
                            let changed = next.phase != support.status.phase
                                && matches!(next.phase, Phase::Ready | Phase::Removed);
                            support.status = next;
                            cx.notify();
                            changed && s.on_models()
                        } else {
                            false
                        };
                        if refresh_models {
                            s.fetch_models(cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        let inspect = api.inspect();
        self.settings.models.support = Some(Support {
            api,
            status,
            _watch: watch,
        });
        self.work(cx, async move { Ok(inspect.await?) }, |s, result, cx| {
            if s.on_models()
                && s.settings.models.support.is_some()
                && let Err(e) = result
            {
                s.toast(e.to_string(), true, cx);
            }
        });
    }

    pub(super) fn inspect_library(&self, cx: &mut Context<Self>) {
        let Some(support) = &self.settings.models.support else {
            return;
        };
        let inspect = support.api.inspect();
        self.work(cx, async move { Ok(inspect.await?) }, |s, result, cx| {
            if s.on_models()
                && s.settings.models.support.is_some()
                && let Err(e) = result
            {
                s.toast(e.to_string(), true, cx);
            }
        });
    }

    fn prepare_library(&self, cx: &mut Context<Self>) {
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move { Ok(core.prepare_sherpa_library().await?) },
            |s, result, cx| {
                if let Err(e) = result
                    && s.on_models()
                    && !s.settings.models.support.as_ref().is_some_and(|v| {
                        matches!(
                            v.api.subscribe().borrow().phase,
                            Phase::Error | Phase::Cancelled
                        )
                    })
                {
                    s.toast(e.to_string(), true, cx);
                }
            },
        );
    }

    fn delete_library(&mut self, cx: &mut Context<Self>) {
        let core = self.desktop.core.clone();
        self.model_op(
            "remove-sherpa-library".into(),
            async move { Ok(core.remove_sherpa_library().await?) },
            |s, _, cx| s.toast(s.t("common.deleted"), false, cx),
            cx,
        );
    }

    pub(super) fn library_controls(&self, support: &Support, cx: &Context<Self>) -> Div {
        let p = self.p;
        let status = &support.status;
        let api = support.api.clone();
        let repo = status.repository_url;
        let phase = status.phase;
        let stage = match phase {
            Phase::Idle | Phase::Removed => "localAsr.notDownloadedBadge",
            Phase::Checking => "localAsr.sherpaEnginePreparing",
            Phase::Downloading => "localAsr.downloading",
            Phase::Verifying => "localAsr.sherpaEngineVerifying",
            Phase::Extracting => "localAsr.sherpaEngineExtracting",
            Phase::Loading => "common.loading",
            Phase::Ready => "localAsr.sherpaEngineReady",
            Phase::Cancelled => "localAsr.cancelled",
            Phase::Error => "localAsr.failed",
        };
        let controls = row()
            .hover_group("sherpa-links")
            .flex_wrap()
            .gap(dp(8.))
            .child(self.status_badge("sherpa-status", self.t(stage), phase == Phase::Ready))
            .child(
                p.tool_in(
                    "sherpa-source",
                    "external",
                    "GitHub · sherpa-onnx",
                    "sherpa-links",
                    Placement::Top,
                )
                .on_press(self.click(cx, move |s, _, _cx| {
                    let _ = s.desktop.core.request_host_action(
                        openless_core::HostAction::OpenExternalUrl(repo.to_string()),
                    );
                })),
            );
        let action_locks = [
            SharedString::from(format!(
                "{} · {}",
                self.t("localAsr.startDownload"),
                bytes(status.total_bytes)
            )),
            self.t("common.cancel"),
            self.t("common.retry"),
        ];
        let controls = match phase.library_action() {
            LibraryAction::Remove => {
                let trigger = p.tool_in(
                    "sherpa-delete",
                    "trash",
                    self.t("experimentalAsr.deleteSupportLibrary"),
                    "sherpa-links",
                    Placement::Top,
                );
                if self.settings.models.busy.contains("remove-sherpa-library") {
                    controls.child(trigger.opacity(0.45).cursor_default())
                } else {
                    controls.child(crate::ui::Popconfirm::new(
                        "confirm-remove-sherpa-library",
                        p,
                        trigger,
                        self.t("experimentalAsr.deleteSupportLibraryConfirm"),
                        self.t("localAsr.delete"),
                        self.t("common.cancel"),
                        self.click(cx, |s, _, cx| s.delete_library(cx)),
                    ))
                }
            }
            LibraryAction::Wait => controls.child(
                p.morph(
                    "sherpa-action-morph",
                    p.control("sherpa-action")
                        .bg(p.surface)
                        .named(self.t("common.loading"))
                        .opacity(0.6)
                        .cursor_default(),
                    self.t("common.cancel"),
                    p.text,
                )
                .lock_labels(action_locks)
                .busy(true),
            ),
            LibraryAction::Cancel => {
                let cancel = self.t("common.cancel");
                controls.child(
                    p.morph(
                        "sherpa-action-morph",
                        p.control("sherpa-action")
                            .bg(p.surface)
                            .named(cancel.clone())
                            .on_press(self.click(cx, move |_, _, _| api.cancel())),
                        cancel,
                        p.text,
                    )
                    .lock_labels(action_locks),
                )
            }
            action @ (LibraryAction::Prepare | LibraryAction::Retry) => {
                let caption: SharedString = if action == LibraryAction::Retry {
                    self.t("common.retry")
                } else {
                    action_locks[0].clone()
                };
                controls.child(
                    p.morph(
                        "sherpa-action-morph",
                        p.control("sherpa-action")
                            .bg(p.surface)
                            .named(caption.clone())
                            .on_press(self.click(cx, |s, _, cx| s.prepare_library(cx))),
                        caption,
                        p.text,
                    )
                    .lock_labels(action_locks),
                )
            }
        };
        self.group_card("")
            .child(self.setting("localAsr.sherpaEngineTitle", "", controls))
            .child(crate::motion::Disclosure {
                id: "sherpa-progress".into(),
                body: matches!(
                    phase,
                    Phase::Downloading | Phase::Verifying | Phase::Extracting
                )
                .then(|| {
                    div().pt(dp(8.)).child(progress_bar(
                        status.downloaded_bytes,
                        status.total_bytes,
                        p,
                    ))
                }),
            })
            .child(crate::motion::Disclosure {
                id: "sherpa-error".into(),
                body: status
                    .error
                    .clone()
                    .map(|error| div().pt(dp(8.)).child(paragraph(error, 12., p.red))),
            })
    }
}
