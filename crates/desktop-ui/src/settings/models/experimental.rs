use super::*;
use gpui_component::Disableable;
use openless_core::experimental_asr::{
    ExperimentalAsrModel as Model, ExperimentalAsrPhase as Phase,
};

impl Workspace {
    fn experimental_enabled(&mut self, model: Model, on: bool, cx: &mut Context<Self>) {
        let Some(service) = self.desktop.core.services().experimental_asr.clone() else {
            return;
        };
        self.model_op(
            model.model_id().to_owned(),
            async move {
                tokio::task::spawn_blocking(move || service.set_enabled(model, on)).await??;
                Ok(())
            },
            |_, _, _| {},
            cx,
        )
    }
    fn experimental_delete(&mut self, model: Model, cx: &mut Context<Self>) {
        let Some(service) = self.desktop.core.services().experimental_asr.clone() else {
            return;
        };
        self.model_op(
            model.model_id().into(),
            async move { Ok(service.delete_model(model).await?) },
            |s, _, cx| s.toast(s.t("common.deleted"), false, cx),
            cx,
        );
    }
    fn ready_acknowledged(&mut self, open: bool, cx: &mut Context<Self>) {
        let Some(service) = self.desktop.core.services().experimental_asr.clone() else {
            return;
        };
        let ready = self
            .settings
            .models
            .experimental
            .iter()
            .filter(|item| item.phase == Phase::Ready && item.needs_guidance)
            .map(|item| item.model)
            .collect::<Vec<_>>();
        self.model_op(
            "acknowledge".into(),
            async move {
                tokio::task::spawn_blocking(move || {
                    ready
                        .into_iter()
                        .try_for_each(|model| service.acknowledge(model))
                })
                .await??;
                Ok(())
            },
            move |s, _, cx| {
                if open {
                    s.route_settings("services", "asr", cx)
                }
            },
            cx,
        )
    }
    pub(super) fn experimental_models(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let state = &self.settings.models;
        let ready = state
            .experimental
            .iter()
            .filter(|item| item.phase == Phase::Ready && item.needs_guidance)
            .map(|item| item.model.name())
            .collect::<Vec<_>>();
        let ready_card = (!ready.is_empty()).then(|| {
            div().pb(dp(14.)).child(
                self.group_card("experimentalAsr.readyTitle")
                    .gap(dp(10.))
                    .child(paragraph(ready.join(" / "), 14., p.ink))
                    .child(paragraph(
                        self.t("experimentalAsr.readyBody"),
                        13.,
                        p.secondary,
                    ))
                    .child(
                        row()
                            .gap(dp(9.))
                            .justify_end()
                            .child(p.button("later", self.t("experimentalAsr.later")).on_press(
                                self.click(cx, |s, _, cx| s.ready_acknowledged(false, cx)),
                            ))
                            .child(
                                p.primary("channels", self.t("experimentalAsr.openChannels"))
                                    .on_press(
                                        self.click(cx, |s, _, cx| s.ready_acknowledged(true, cx)),
                                    ),
                            ),
                    ),
            )
        });
        let mut body = col().child(crate::motion::Disclosure {
            id: "experimental-ready-guidance".into(),
            body: ready_card,
        });
        for (i, model) in Model::ALL.into_iter().enumerate() {
            let status = state.experimental.iter().find(|s| s.model == model);
            let enabled = status.is_some_and(|v| v.enabled);
            let phase = status.map_or(Phase::Disabled, |s| s.phase);
            let available = status.is_some_and(|s| s.available);
            let busy = state.busy.contains(model.model_id()) || phase == Phase::Removing;
            let (label_key, desc) = match model {
                Model::SenseVoice => ("senseVoiceLabel", "senseVoiceDescription"),
                Model::EmbeddingGemma => ("gemmaLabel", "gemmaDescription"),
                Model::TextStream => ("textStreamLabel", "textStreamDescription"),
            };
            let downloaded = status.map_or(0, |v| v.downloaded_bytes);
            let total = status.map_or_else(
                || model.files().iter().map(|v| v.size_bytes).sum(),
                |v| v.total_bytes,
            );
            let stage = self.t(&format!(
                "experimentalAsr.phases.{}",
                serde_json::json!(phase).as_str().unwrap_or("disabled")
            ));
            let title = self.t(&format!("experimentalAsr.{label_key}"));
            let show_remove = !enabled && downloaded > 0;
            let mut card = self
                .group_card("")
                .child(
                    row()
                        .gap(dp(8.))
                        .child(label(title.clone(), 15., p.ink).font_weight(FontWeight::SEMIBOLD))
                        .when(model == Model::SenseVoice, |d| {
                            d.child(
                                p.badge(self.t("experimentalAsr.recommended"))
                                    .bg(p.subtle)
                                    .text_color(p.blue),
                            )
                        })
                        .child(div().flex_1())
                        .child(
                            row()
                                .flex_shrink_0()
                                .child(self.status_badge(
                                    ("exp-status", i),
                                    stage,
                                    phase == Phase::Ready,
                                ))
                                .child(crate::motion::RevealX {
                                    id: ("exp-remove-slot", i).into(),
                                    open: show_remove,
                                    width_dp: 38.,
                                    body: show_remove.then(|| {
                                        let verb = self.t("localAsr.delete");
                                        let trigger = p.tool(("remove", i), "trash", verb.clone());
                                        let action = if busy {
                                            trigger
                                                .opacity(0.35)
                                                .cursor_default()
                                                .into_any_element()
                                        } else {
                                            crate::ui::Popconfirm::new(
                                                ("remove-experimental-model", i),
                                                p,
                                                trigger,
                                                self.lang.fmt(
                                                    "localAsr.deleteConfirm",
                                                    &[("name", model.name().into())],
                                                ),
                                                verb,
                                                self.t("common.cancel"),
                                                self.click(cx, move |s, _, cx| {
                                                    s.experimental_delete(model, cx)
                                                }),
                                            )
                                            .into_any_element()
                                        };
                                        div().pl(dp(8.)).child(action).into_any_element()
                                    }),
                                }),
                        )
                        .child(
                            self.switch_control(
                                ("model", i),
                                title.clone(),
                                enabled,
                                cx,
                                move |s, on, _, cx| s.experimental_enabled(model, on, cx),
                            )
                            .disabled(busy || (!available && !enabled)),
                        ),
                )
                .child(div().pt(dp(9.)).child(paragraph(
                    self.t(&format!("experimentalAsr.{desc}")),
                    13.,
                    p.secondary,
                )))
                .child(div().pt(dp(9.)).child(p.numeric(bytes(total), 12., p.muted)));
            let unavail_reason = (!available).then(|| {
                status
                    .and_then(|v| v.unavailable_reason.as_ref())
                    .and_then(|r| self.lang.find(&format!("experimentalAsr.{r}")))
                    .unwrap_or_else(|| self.t("experimentalAsr.desktopRuntimeRequired"))
            });
            let show_progress = matches!(phase, Phase::Downloading | Phase::Preparing)
                || downloaded > 0 && downloaded < total;
            let error_text = status.and_then(|v| v.error.clone());
            let error_or_retry = (phase == Phase::Failed || error_text.is_some()).then(|| {
                row()
                    .w_full()
                    .pt(dp(9.))
                    .gap(dp(10.))
                    .items_center()
                    .when_else(
                        error_text.is_some(),
                        |d| {
                            d.child(
                                paragraph(error_text.unwrap_or_default(), 12., p.red).flex_1(),
                            )
                        },
                        |d| d.child(div().flex_1()),
                    )
                    .when(phase == Phase::Failed, |d| {
                        d.child(
                            p.button(("retry", i), self.t("experimentalAsr.retry"))
                                .on_press(self.click(cx, move |s, _, cx| {
                                    s.experimental_enabled(model, enabled, cx)
                                })),
                        )
                    })
            });
            card = card
                .child(crate::motion::Disclosure {
                    id: ("exp-unavail", i).into(),
                    body: unavail_reason
                        .map(|reason| div().pt(dp(9.)).child(paragraph(reason, 12., p.muted))),
                })
                .child(crate::motion::Disclosure {
                    id: ("exp-progress", i).into(),
                    body: show_progress
                        .then(|| div().pt(dp(9.)).child(progress_bar(downloaded, total, p))),
                })
                .child(crate::motion::Disclosure {
                    id: ("exp-error", i).into(),
                    body: error_or_retry,
                });
            body = body.child(div().pb(dp(14.)).child(card))
        }
        body.child(div().pb(dp(14.)).child(paragraph(
            self.t("experimentalAsr.memoryHint"),
            12.,
            p.muted,
        )))
        .child(
            row().justify_end().child(
                p.button("open-asr", self.t("experimentalAsr.openChannels"))
                    .on_press(self.click(cx, |s, _, cx| s.route_settings("services", "asr", cx))),
            ),
        )
    }
}
