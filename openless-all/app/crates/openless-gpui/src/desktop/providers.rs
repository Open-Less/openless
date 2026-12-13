use super::{Desktop, Dialog, Page};
use gpui::{Context, Div, div, prelude::*};
use openless_core::{ChannelKind, ProviderSlot};

impl Desktop {
    pub(super) fn services(&self, cx: &Context<Self>) -> Div {
        let mut panel =
            self.card()
                .child(self.link("models", "modal.serviceViews.models", Page::Models, cx));
        for (kind, key) in [
            (ChannelKind::Asr, "overview.asrKind"),
            (ChannelKind::Llm, "overview.llmKind"),
        ] {
            panel = panel.child(self.row().child(div().flex_1().child(self.t(key))).child(
                self.button(
                    key,
                    self.t("settings.channels.add"),
                    cx,
                    move |view, window, cx| {
                        view.present(Dialog::Channel(kind, String::new()), window, cx);
                    },
                ),
            ));
            for (i, (_, channel)) in self
                .data
                .channels
                .iter()
                .enumerate()
                .filter(|(_, (k, _))| *k == kind)
            {
                let target = channel.id.clone();
                let edit = target.clone();
                let validate = target.clone();
                let status = match &channel.last_test {
                    Some(test) if test.ok => "settings.channels.passed",
                    Some(_) => "settings.channels.failedPlain",
                    None => "settings.channels.notVerified",
                };
                panel = panel.child(
                    self.row()
                        .child(div().flex_1().child(channel.name.clone()))
                        .child(self.label(channel.provider_type.clone()))
                        .child(self.label(self.t(status)))
                        .child(self.button(
                            ("verify", i),
                            self.t("settings.channels.verify"),
                            cx,
                            move |view, _, cx| {
                                view.validate_channel(kind, validate.clone(), cx);
                            },
                        ))
                        .child(self.button(
                            ("edit", i),
                            self.t("settings.channels.edit"),
                            cx,
                            move |view, window, cx| {
                                view.present(Dialog::Channel(kind, edit.clone()), window, cx);
                            },
                        ))
                        .child(self.button(
                            ("use", i),
                            self.t("settings.channels.enabled"),
                            cx,
                            move |view, _, cx| {
                                let slot = if kind == ChannelKind::Asr {
                                    ProviderSlot::Asr
                                } else {
                                    ProviderSlot::Llm
                                };
                                let backend = view.backend.clone();
                                let target = target.clone();
                                view.perform(cx, async move {
                                    backend.set_active_provider(slot, target).await?;
                                    Ok(())
                                });
                            },
                        )),
                );
            }
        }
        panel
    }

    pub(super) fn models(&self, cx: &Context<Self>) -> Div {
        let mut list = self.card();
        for (i, model) in self.data.models.iter().enumerate() {
            let target = model.target.clone();
            let test_target = target.clone();
            let installed = model.installed;
            if let Some(progress) = self.downloads.get(target.model_id()) {
                let size = if progress.bytes_total > 0 {
                    format!(
                        "{}%",
                        progress.bytes_downloaded.saturating_mul(100) / progress.bytes_total
                    )
                } else {
                    format!("{} MiB", progress.bytes_downloaded / 1_048_576)
                };
                list = list.child(
                    self.row()
                        .child(div().flex_1().child(model.display_name.clone()))
                        .child(self.label(size))
                        .child(self.button(
                            ("cancel-download", i),
                            self.t("localAsr.cancelDownload"),
                            cx,
                            move |view, _, _| {
                                let backend = view.backend.clone();
                                let sender = view.sender.clone();
                                let target = target.clone();
                                tokio::spawn(async move {
                                    if let Err(error) =
                                        backend.services().local_asr.cancel_download(target).await
                                    {
                                        let _ = sender
                                            .send(crate::Message::Failure(error.to_string()))
                                            .await;
                                    }
                                });
                            },
                        )),
                );
                continue;
            }
            let label = self.t(if installed {
                "settings.channels.enabled"
            } else {
                "localAsr.download"
            });
            list = list.child(
                self.row()
                    .child(div().flex_1().child(model.display_name.clone()))
                    .child(self.label(model.family.clone()))
                    .when(installed, |row| {
                        row.child(self.button(
                            ("test-model", i),
                            self.t("localAsr.test"),
                            cx,
                            move |view, _, cx| {
                                let backend = view.backend.clone();
                                let sender = view.sender.clone();
                                let target = test_target.clone();
                                view.perform(cx, async move {
                                    let result =
                                        backend.services().local_asr.test_model(target).await?;
                                    let _ = sender
                                        .send(crate::Message::ModelTest(Box::new(result)))
                                        .await;
                                    Ok(())
                                });
                            },
                        ))
                    })
                    .child(self.button(("model", i), label, cx, move |view, _, cx| {
                        let backend = view.backend.clone();
                        let target = target.clone();
                        view.perform(cx, async move {
                            let engine = &backend.services().local_asr;
                            if installed {
                                engine.set_active_model(target).await?;
                            } else {
                                engine.start_download(target, None).await?;
                            }
                            Ok(())
                        });
                    })),
            );
            if let Some(result) = self
                .tested_model
                .as_ref()
                .filter(|result| result.target == model.target)
            {
                list = list.child(
                    self.card()
                        .child(self.label(format!(
                            "{} · {} ms + {} ms",
                            result.backend, result.load_ms, result.transcribe_ms
                        )))
                        .child(
                            self.row()
                                .child(self.label(self.t("localAsr.testExpected")))
                                .child(result.expected_text.clone()),
                        )
                        .child(
                            self.row()
                                .child(self.label(self.t("localAsr.testActual")))
                                .child(result.transcribed_text.clone()),
                        ),
                );
            }
        }
        list
    }
}
