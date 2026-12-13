use super::{Desktop, Dialog, Page};
use gpui::{Context, Div, PromptButton, PromptLevel, div, prelude::*, px};
use openless_core::{
    ChannelKind, ProviderKind, ProviderSlot, provider_rules::provider_descriptors,
    shared_types::PipelineMode,
};

impl Desktop {
    pub(super) fn services(&self, cx: &Context<Self>) -> Div {
        let prefs = self.backend.get_preferences();
        let current = prefs.pipeline_mode;
        let mut modes = self.row().flex_wrap().child(
            div()
                .flex_1()
                .child(self.t("settings.providers.pipelineModeLabel")),
        );
        for (name, mode) in [
            ("pipelineModeTraditional", PipelineMode::Traditional),
            ("pipelineModeMultimodal", PipelineMode::Multimodal),
            ("pipelineModeDeepseek", PipelineMode::Deepseek),
        ] {
            modes = modes.child(
                self.button(
                    name,
                    self.t(&format!("settings.providers.{name}")),
                    cx,
                    move |view, _, cx| {
                        view.detail = Some(if mode == PipelineMode::Multimodal {
                            "omni"
                        } else if mode == PipelineMode::Deepseek {
                            "deepseek"
                        } else {
                            "asr"
                        });
                        view.update_setting(cx, move |p| {
                            p.pipeline_mode = mode;
                            p.multimodal_pipeline_enabled = mode == PipelineMode::Multimodal;
                        });
                    },
                )
                .when(mode == current, |b| b.bg(self.colors.active)),
            );
        }
        let section = self.detail.unwrap_or(match current {
            PipelineMode::Traditional => "asr",
            PipelineMode::Deepseek => "deepseek",
            PipelineMode::Multimodal => "omni",
        });
        let mut toolbar = self.row().flex_wrap();
        for key in ["deepseek", "asr", "llm", "omni", "models"] {
            toolbar = toolbar.child(
                self.button(
                    key,
                    self.t(&format!("modal.serviceViews.{key}")),
                    cx,
                    move |view, window, cx| {
                        if key == "models" {
                            view.navigate(Page::Models, window, cx);
                        } else {
                            view.detail = Some(key);
                            cx.notify();
                        }
                    },
                )
                .when(section == key, |b| b.bg(self.colors.active)),
            );
        }
        let mut body = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                self.card()
                    .child(modes)
                    .child(self.label(self.t("settings.providers.pipelineModeHint"))),
            )
            .child(toolbar);
        if section == "deepseek" {
            return body.child(self.deepseek_settings(cx));
        }
        if section == "omni" {
            let mut list = self
                .card()
                .child(self.t("settings.providers.omniTitle"))
                .child(self.label(self.t("settings.providers.omniDesc")));
            for (i, item) in provider_descriptors(ProviderKind::Omni)
                .into_iter()
                .enumerate()
            {
                let id = item.provider_type.into_inner();
                let selected = prefs.active_omni_provider == id;
                let edit = id.clone();
                let test = id.clone();
                list = list.child(
                    self.row()
                        .child(div().flex_1().truncate().child(
                            self.t(&format!("settings.providers.presets.{}", item.label_key)),
                        ))
                        .child(self.button(
                            ("omni-verify", i),
                            self.t("settings.channels.verify"),
                            cx,
                            move |view, _, cx| {
                                let backend = view.backend.clone();
                                let target = test.clone();
                                let sender = view.sender.clone();
                                let text = view.t("settings.channels.passed");
                                let fail = view.t("settings.channels.failedPlain");
                                view.perform(cx, async move {
                                    let check = backend
                                        .services()
                                        .provider
                                        .validate(openless_core::ProviderRequest {
                                            kind: ProviderKind::Omni,
                                            thinking_enabled: false,
                                            channel_id: Some(target),
                                        })
                                        .await?;
                                    anyhow::ensure!(check.ok, "{fail}");
                                    let _ = sender
                                        .send(crate::Message::Host(
                                            openless_core::HostAction::Notify(text),
                                        ))
                                        .await;
                                    Ok(())
                                });
                            },
                        ))
                        .child(self.icon_button(
                            ("omni-edit", i),
                            "pencil",
                            self.t("settings.channels.edit"),
                            cx,
                            move |view, window, cx| {
                                view.present(
                                    Dialog::Channel(ChannelKind::Asr, edit.clone()),
                                    window,
                                    cx,
                                );
                            },
                        ))
                        .child(
                            self.button(
                                ("omni-enable", i),
                                self.t(if selected {
                                    "settings.channels.current"
                                } else {
                                    "settings.channels.enabled"
                                }),
                                cx,
                                move |view, _, cx| {
                                    let id = id.clone();
                                    let backend = view.backend.clone();
                                    view.perform(cx, async move {
                                        backend.set_active_provider(ProviderSlot::Omni, id).await?;
                                        Ok(())
                                    });
                                },
                            )
                            .when(selected, |b| b.text_color(self.colors.accent)),
                        ),
                );
            }
            return body.child(list);
        }
        let kind = if section == "asr" {
            ChannelKind::Asr
        } else {
            ChannelKind::Llm
        };
        let providers = provider_descriptors(if kind == ChannelKind::Asr {
            ProviderKind::Asr
        } else {
            ProviderKind::Llm
        });
        let channels: Vec<_> = self
            .data
            .channels
            .iter()
            .filter(|(k, _)| *k == kind)
            .map(|(_, channel)| channel)
            .collect();
        let mut list = self.card().child(
            self.row()
                .justify_between()
                .child(self.t(if kind == ChannelKind::Asr {
                    "settings.channels.asrTitle"
                } else {
                    "settings.channels.llmTitle"
                }))
                .child(
                    self.button(
                        "new-provider",
                        self.t("settings.channels.add"),
                        cx,
                        move |view, window, cx| {
                            view.present(Dialog::Channel(kind, String::new()), window, cx);
                        },
                    )
                    .bg(self.colors.ink)
                    .text_color(self.colors.surface)
                    .child(crate::assets::icon("plus")),
                ),
        );
        if channels.is_empty() {
            list = list.child(self.label(self.t("settings.channels.empty")));
        }
        for (i, channel) in channels.iter().enumerate() {
            let id = channel.id.clone();
            let edit = id.clone();
            let toggle = id.clone();
            let remove = id.clone();
            let status = match &channel.last_test {
                Some(test) if test.ok => format!(
                    "{}  {} ms",
                    self.t("settings.channels.passed"),
                    test.latency_ms.unwrap_or_default()
                ),
                Some(test) => test
                    .error
                    .clone()
                    .filter(|error| !error.is_empty())
                    .unwrap_or_else(|| self.t("settings.channels.failedPlain")),
                None => self.t("settings.channels.notVerified"),
            };
            let enabled = channel.enabled;
            let name = channel.name.clone();
            let provider = providers
                .iter()
                .find(|p| p.provider_type.as_str() == channel.provider_type)
                .map(|p| self.t(&format!("settings.providers.presets.{}", p.label_key)))
                .unwrap_or_else(|| channel.provider_type.clone());
            let mut row = self
                .row()
                .border_t_1()
                .border_color(self.colors.line)
                .pt_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(name.clone()))
                        .child(self.label(provider)),
                )
                .child(self.label(status).max_w(px(160.)).truncate())
                .child(self.button(
                    ("verify", i),
                    self.t("settings.channels.verify"),
                    cx,
                    move |view, _, cx| view.validate_channel(kind, id.clone(), cx),
                ))
                .child(
                    self.button(
                        ("enabled", i),
                        self.t(if enabled {
                            "settings.channels.enabled"
                        } else {
                            "settings.channels.disabled"
                        }),
                        cx,
                        move |view, _, cx| {
                            let id = toggle.clone();
                            let backend = view.backend.clone();
                            view.perform(cx, async move {
                                backend.set_channel_enabled(kind, id, !enabled).await?;
                                Ok(())
                            });
                        },
                    )
                    .when(enabled, |b| {
                        b.text_color(self.colors.accent).bg(self.colors.active)
                    }),
                )
                .child(self.icon_button(
                    ("edit", i),
                    "pencil",
                    self.t("settings.channels.edit"),
                    cx,
                    move |view, window, cx| {
                        view.present(Dialog::Channel(kind, edit.clone()), window, cx)
                    },
                ));
            if i > 0 {
                let mut ids: Vec<_> = channels.iter().map(|channel| channel.id.clone()).collect();
                ids.swap(i, i - 1);
                row = row.child(self.button(("raise", i), "↑", cx, move |view, _, cx| {
                    let ids = ids.clone();
                    let backend = view.backend.clone();
                    view.perform(cx, async move {
                        backend.reorder_channels(kind, ids).await?;
                        Ok(())
                    });
                }));
            }
            list = list.child(row.child(self.icon_button(
                ("remove", i),
                "trash",
                self.t("settings.channels.delete"),
                cx,
                move |view, window, cx| {
                    let answer = window.prompt(
                        PromptLevel::Warning,
                        &view.t("settings.channels.delete"),
                        Some(
                            &view
                                .t("settings.channels.deleteScope")
                                .replace("{{name}}", &name),
                        ),
                        &[
                            PromptButton::ok(view.t("common.delete")),
                            PromptButton::cancel(view.t("common.cancel")),
                        ],
                        cx,
                    );
                    let backend = view.backend.clone();
                    let id = remove.clone();
                    view.perform(cx, async move {
                        if answer.await? == 0 {
                            backend.delete_channel(kind, id).await?;
                        }
                        Ok(())
                    });
                },
            )));
            if let Some(status) = self.data.account_status.get(&channel.id) {
                list = list.child(self.account_panel(&channel.id, status, cx));
            }
        }
        body = body.child(list);
        body.child(self.label(self.t("settings.channels.orderHint")))
    }

    fn experiment_models(&self, cx: &Context<Self>) -> Div {
        use openless_core::experimental_asr::ExperimentalAsrPhase as Phase;
        let mut panel = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.label(self.t("experimentalAsr.description")));
        let Some(service) = &self.backend.services().experimental_asr else {
            return panel.child(self.label(self.t("experimentalAsr.desktopRuntimeRequired")));
        };
        for (i, item) in self.data.experimental_models.iter().enumerate() {
            let model = item.model;
            let enabled = item.enabled;
            let loading = matches!(
                item.phase,
                Phase::Downloading | Phase::Preparing | Phase::Removing
            );
            let phase = serde_json::to_value(item.phase).unwrap_or_default();
            let mut row = self
                .row()
                .child(div().flex_1().min_w_0().child(model.name()))
                .child(self.label(self.t(&format!(
                    "experimentalAsr.phases.{}",
                    phase.as_str().unwrap_or("disabled")
                ))));
            if item.available || enabled {
                let task = service.clone();
                let retry = item.phase == Phase::Failed;
                row = row.child(
                    self.button(
                        ("experiment-enable", i),
                        self.t(if retry {
                            "experimentalAsr.retry"
                        } else if enabled {
                            "settings.advanced.disable"
                        } else {
                            "settings.advanced.enable"
                        }),
                        cx,
                        move |view, _, cx| {
                            let task = task.clone();
                            view.perform(cx, async move {
                                task.set_enabled(model, retry || !enabled)?;
                                Ok(())
                            });
                        },
                    )
                    .bg(self.colors.active),
                );
            }
            if !enabled && item.downloaded_bytes > 0 && !loading {
                let task = service.clone();
                row = row.child(self.icon_button(
                    ("experiment-delete", i),
                    "trash",
                    self.t("experimentalAsr.deleteSupportLibrary"),
                    cx,
                    move |view, window, cx| {
                        let reply = window.prompt(
                            PromptLevel::Warning,
                            &view.t("experimentalAsr.deleteSupportLibraryConfirm"),
                            Some(model.name()),
                            &[
                                PromptButton::ok(view.t("common.delete")),
                                PromptButton::cancel(view.t("common.cancel")),
                            ],
                            cx,
                        );
                        let task = task.clone();
                        view.perform(cx, async move {
                            if reply.await? == 0 {
                                task.delete_model(model).await?;
                            }
                            Ok(())
                        });
                    },
                ));
            }
            let mut card = self.card().child(row);
            if let Some(reason) = &item.unavailable_reason {
                card = card.child(self.label(self.t(&format!("experimentalAsr.{reason}"))));
            }
            if let Some(error) = &item.error {
                card = card.child(self.label(error.clone()));
            }
            if loading && item.total_bytes > 0 {
                let progress = item.downloaded_bytes as f32 / item.total_bytes as f32;
                card = card.child(
                    div().w_full().rounded_full().bg(self.colors.muted).child(
                        div()
                            .w(gpui::relative(progress.clamp(0., 1.)))
                            .h(px(5.))
                            .bg(self.colors.accent)
                            .rounded_full(),
                    ),
                );
            }
            if item.needs_guidance && item.phase == Phase::Ready {
                let task = service.clone();
                card = card.child(self.button(
                    ("open-channels", i),
                    self.t("experimentalAsr.openChannels"),
                    cx,
                    move |view, window, cx| {
                        if let Err(error) = task.acknowledge(model) {
                            view.notice = Some(error.to_string());
                            cx.notify();
                            return;
                        }
                        view.navigate(Page::Services, window, cx);
                        view.detail = Some("asr");
                    },
                ));
            }
            panel = panel.child(card);
        }
        panel.child(self.label(self.t("experimentalAsr.memoryHint")))
    }

    pub(super) fn models(&self, cx: &Context<Self>) -> Div {
        if cfg!(target_os = "macos") {
            return self.experiment_models(cx);
        }
        let mut list = self.card();
        for (i, model) in self.data.models.iter().enumerate() {
            let target = model.target.clone();
            let test_target = target.clone();
            let delete_target = target.clone();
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
                        row.child(self.icon_button(
                            ("model-delete", i),
                            "trash",
                            self.t("common.delete"),
                            cx,
                            move |view, window, cx| {
                                let answer = window.prompt(
                                    PromptLevel::Warning,
                                    &view.t("settings.providers.localAsrDelete"),
                                    Some(delete_target.model_id()),
                                    &[
                                        PromptButton::ok(view.t("common.delete")),
                                        PromptButton::cancel(view.t("common.cancel")),
                                    ],
                                    cx,
                                );
                                let backend = view.backend.clone();
                                let target = delete_target.clone();
                                view.perform(cx, async move {
                                    if answer.await? == 0 {
                                        backend.services().local_asr.delete_model(target).await?;
                                    }
                                    Ok(())
                                });
                            },
                        ))
                    })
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
                                let provider_id = match target.runtime {
                                    openless_core::LocalAsrRuntime::SherpaOnnx => {
                                        "sherpa-onnx-local"
                                    }
                                    openless_core::LocalAsrRuntime::Foundry => {
                                        "foundry-local-whisper"
                                    }
                                    openless_core::LocalAsrRuntime::Generic => {
                                        engine.set_active_model(target).await?;
                                        return Ok(());
                                    }
                                };
                                backend
                                    .activate_local_asr(
                                        openless_core::domains::LocalAsrActivationRequest {
                                            target,
                                            provider_id: provider_id.into(),
                                        },
                                    )
                                    .await?;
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
