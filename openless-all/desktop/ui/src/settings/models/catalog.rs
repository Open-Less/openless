use super::*;
use openless_core::{
    FoundryRuntimeSource as Source, LocalAsrActivationRequest, LocalAsrMirror as Mirror,
};
use std::path::PathBuf;
#[derive(Clone, Copy)]
enum Operation {
    Fetch,
    Cancel,
    Prepare,
    Test,
    Clean,
    Remove,
}
impl Workspace {
    pub(super) fn use_local_model(
        &mut self,
        target: LocalAsrTarget,
        activate: bool,
        cx: &mut Context<Self>,
    ) {
        let core = self.desktop.core.clone();
        let key = target.model_id().to_owned();
        self.model_op(
            key,
            async move {
                if activate {
                    core.activate_local_asr(LocalAsrActivationRequest {
                        provider_id: target.runtime.provider_id().into(),
                        target,
                    })
                    .await?;
                } else {
                    core.services().local_asr.set_active_model(target).await?;
                }
                Ok(())
            },
            |s, _, cx| {
                s.refresh_preferences();
                s.toast(s.t("common.saved"), false, cx)
            },
            cx,
        );
    }
    fn model_action(&mut self, target: LocalAsrTarget, action: Operation, cx: &mut Context<Self>) {
        let core = self.desktop.core.clone();
        let api = core.services().local_asr.clone();
        let key = target.model_id().to_owned();
        let progress_key = key.clone();
        let mirror = self
            .settings
            .models
            .engines
            .iter()
            .find(|e| e.settings.runtime == target.runtime)
            .map(|e| e.settings.mirror);
        let lock = if matches!(action, Operation::Cancel) {
            format!("cancel-{key}")
        } else {
            key.clone()
        };
        self.model_op(
            lock,
            async move {
                match action {
                    Operation::Fetch => {
                        api.start_download(target.clone(), mirror).await?;
                        // Select the model the user actually downloaded
                        // (this exact target id), inside the same async
                        // operation so it completes *before* model_op's
                        // fetch_models/refresh. Previously nothing set
                        // the active model on download completion, so
                        // the preference stayed at the default (first
                        // catalog entry) and only that row showed active.
                        api.set_active_model(target).await?;
                    }
                    Operation::Cancel => api.cancel_download(target).await?,
                    Operation::Prepare => {
                        api.prepare(target).await?;
                    }
                    Operation::Test => return Ok(Some(api.test_model(target).await?)),
                    Operation::Clean => api.cleanup_incomplete(target).await?,
                    Operation::Remove => api.delete_model(target).await?,
                }
                Ok(None)
            },
            move |s, test, cx| {
                if matches!(
                    action,
                    Operation::Remove | Operation::Clean | Operation::Cancel
                ) {
                    s.settings.models.download.remove(&progress_key);
                    s.settings.models.detail = None;
                }
                if let Some(test) = test {
                    s.settings.models.test = Some(test)
                }
                match action {
                    Operation::Remove => s.toast(s.t("common.deleted"), false, cx),
                    Operation::Cancel => s.toast(s.t("desktop.cancelled"), false, cx),
                    Operation::Clean => s.toast(s.t("desktop.cleaned"), false, cx),
                    Operation::Fetch | Operation::Prepare | Operation::Test => {}
                }
            },
            cx,
        )
    }
    fn confirm_model_action(
        &mut self,
        target: LocalAsrTarget,
        action: Operation,
        name: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (title, info) = match action {
            Operation::Clean => ("localAsr.cleanupIncomplete", "localAsr.cleanupScope"),
            Operation::Cancel => ("localAsr.cancelDownload", "localAsr.cancelDownloadTitle"),
            _ => ("localAsr.delete", "localAsr.deleteConfirm"),
        };
        self.destructive(
            self.t(title),
            self.lang.fmt(info, &[("name", name)]),
            self.t(title),
            w,
            cx,
            move |s, _, cx| {
                s.confirmed(cx);
                s.model_action(target.clone(), action, cx)
            },
        )
    }
    fn model_detail(&mut self, target: LocalAsrTarget, cx: &mut Context<Self>) {
        let state = &mut self.settings.models;
        if state.detail.as_ref().is_some_and(|d| d.target == target) {
            state.detail = None;
            cx.notify();
            return;
        }
        let api = self.desktop.core.services().local_asr.clone();
        let mirror = state
            .engines
            .iter()
            .find(|engine| engine.settings.runtime == target.runtime)
            .map(|e| e.settings.mirror);
        state.detail = Some(Detail {
            target: target.clone(),
            card: None,
            info: None,
            loading: true,
        });
        let current = target.clone();
        self.work(
            cx,
            async move {
                let (info, card) = tokio::join!(
                    api.remote_info(target.clone(), mirror),
                    api.model_card(target, mirror)
                );
                Ok((info.ok(), card.ok()))
            },
            move |s, result, _| {
                if let Some(detail) = s
                    .settings
                    .models
                    .detail
                    .as_mut()
                    .filter(|d| d.target == current)
                {
                    detail.loading = false;
                    if let Ok((info, card)) = result {
                        detail.info = info;
                        detail.card = card
                    }
                }
            },
        );
        cx.notify()
    }
    fn set_storage(&mut self, path: Option<PathBuf>, w: &mut Window, cx: &mut Context<Self>) {
        let title = self.t(if path.is_none() {
            "localAsr.storageReset"
        } else {
            "localAsr.storageChoose"
        });
        let desc = self.lang.fmt(
            if path.is_none() {
                "localAsr.storageResetConfirm"
            } else {
                "localAsr.storageChangeConfirm"
            },
            &[(
                "path",
                path.as_ref().map_or_else(
                    || self.t("localAsr.storageDefault").to_string(),
                    |p| p.display().to_string(),
                ),
            )],
        );
        self.dialog(
            title,
            desc,
            self.t("common.confirmAction"),
            vec![],
            w,
            cx,
            move |s, _, _, cx| {
                let api = s.desktop.core.services().local_asr.clone();
                let destination = path.clone();
                s.save_dialog(
                    cx,
                    async move { Ok(api.set_models_base_dir(destination).await?) },
                    |s, status, cx| {
                        let needs_restart = status.restart_required;
                        s.settings.models.storage = Some(status);
                        if needs_restart {
                            let spec = crate::notifications::NotificationSpec::new(
                                s.t("desktop.modelRestartTitle"),
                                s.t("localAsr.runtimeDownloadRestart"),
                                crate::notifications::NotifKind::Warning,
                            )
                            .key("model-storage-restart")
                            .decision()
                            .action(crate::notifications::NotifAction::primary(
                                s.t("desktop.restartApp"),
                                std::rc::Rc::new(|s, _, cx| s.request_restart(cx)),
                            ));
                            s.notify(spec, cx);
                        } else {
                            s.resolve_notification("model-storage-restart", cx);
                        }
                        s.fetch_models(cx)
                    },
                );
            },
        );
    }
    fn choose_model_dir(&self, w: &mut Window, cx: &mut Context<Self>) {
        let request = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(self.t("localAsr.storageChooseTitle")),
            file_extensions: Vec::new(),
        });
        cx.spawn_in(w, async move |view, cx| match request.await {
            Ok(Ok(Some(files))) if !files.is_empty() => {
                let _ = view.update_in(cx, |s, w, cx| {
                    if s.on_models() && !s.has_dialog() {
                        s.set_storage(files.into_iter().next(), w, cx)
                    }
                });
            }
            Ok(Err(error)) => {
                let _ = view.update(cx, |s, cx| s.toast(error.to_string(), true, cx));
            }
            _ => {}
        })
        .detach();
    }
    fn storage_settings(&self, settings: &LocalAsrStorageSettings, cx: &Context<Self>) -> Div {
        let p = self.p;
        let path = settings.models_root_dir.clone();
        let body = self
            .group_card("localAsr.storageTitle")
            .gap(dp(8.))
            .child(paragraph(self.t("localAsr.storageDesc"), 13., p.muted))
            .child(paragraph(path.display().to_string(), 13., p.text))
            .child(
                row()
                    .gap(dp(8.))
                    .flex_wrap()
                    .child(
                        p.button("reveal-models", self.t("localAsr.storageReveal"))
                            .on_press(self.click(cx, move |_, _, cx| cx.reveal_path(&path))),
                    )
                    .child(
                        p.button("choose-directory", self.t("localAsr.storageChoose"))
                            .on_press(self.click(cx, |s, w, cx| s.choose_model_dir(w, cx))),
                    )
                    .when(!settings.is_default, |d| {
                        d.child(
                            p.button("reset-directory", self.t("localAsr.storageReset"))
                                .on_press(self.click(cx, |s, w, cx| s.set_storage(None, w, cx))),
                        )
                    }),
            );
        body.child(crate::motion::Disclosure {
            id: "storage-restart-notice".into(),
            body: settings.restart_required.then(|| {
                row()
                    .w_full()
                    .pt(dp(8.))
                    .gap(dp(10.))
                    .child(
                        paragraph(self.t("localAsr.runtimeDownloadRestart"), 13., p.muted)
                            .flex_1(),
                    )
                    .child(
                        p.button("storage-restart-now", self.t("desktop.restartApp"))
                            .on_press(self.click(cx, |s, _, cx| s.request_restart(cx))),
                    )
            }),
        })
    }
    fn engine_options(&self, engine: &Engine, index: usize, cx: &Context<Self>) -> Div {
        let p = self.p;
        let settings = &engine.settings;
        let runtime = settings.runtime;
        let mut body = self.group_card(engine_title(runtime));
        if let Some(status) = &engine.status {
            let name = if status.loaded {
                self.lang.fmt(
                    "localAsr.engineLoaded",
                    &[(
                        "model",
                        status
                            .model_id
                            .clone()
                            .unwrap_or_else(|| status.active_model.clone()),
                    )],
                )
            } else {
                self.t("localAsr.engineUnloaded")
            };
            let loaded = status.loaded;
            let preparing = status.operation.is_some();
            let key = if preparing {
                "localAsr.foundryCancelPrepare"
            } else if loaded {
                "localAsr.releaseNow"
            } else {
                "localAsr.loadNow"
            };
            let btn_label = self.t(key);
            let control = p.morph(
                ("load-morph", index),
                p.control(("load", index))
                    .bg(p.surface)
                    .named(btn_label.clone())
                    .on_press(self.click(cx, move |s, _, cx| {
                        let api = s.desktop.core.services().local_asr.clone();
                        s.model_op(
                            format!("engine-{index}"),
                            async move {
                                if preparing {
                                    api.cancel_prepare(runtime).await?
                                } else if loaded {
                                    api.release(runtime).await?
                                } else {
                                    api.preload(runtime).await?
                                }
                                Ok(())
                            },
                            |_, _, _| {},
                            cx,
                        )
                    })),
                btn_label,
                p.text,
            );
            body = body
                .child(
                    self.setting(
                        "localAsr.engineStatusLabel",
                        "",
                        row()
                            .gap(dp(9.))
                            .child(self.status_badge(("engine-status", index), name, loaded))
                            .child(control),
                    ),
                )
                .child(crate::motion::Disclosure {
                    id: ("engine-last-error", index).into(),
                    body: status
                        .last_error
                        .as_ref()
                        .map(|error| div().pt(dp(6.)).child(paragraph(error.clone(), 12., p.red))),
                });
        }
        let keep = [
            (0, "keepImmediate"),
            (60, "keep1min"),
            (300, "keep5min"),
            (1800, "keep30min"),
            (
                openless_core::LOCAL_ASR_KEEP_LOADED_FOREVER_SECS,
                "keepForever",
            ),
        ];
        let options = keep
            .iter()
            .map(|(seconds, key)| {
                (
                    self.t(&format!("localAsr.{key}")),
                    *seconds == settings.keep_loaded_secs,
                )
            })
            .collect::<Vec<_>>();
        let value = options
            .iter()
            .find(|v| v.1)
            .map(|v| v.0.clone())
            .unwrap_or_else(|| format!("{}\u{00A0}s", settings.keep_loaded_secs).into());
        body = body.child(self.setting(
            "localAsr.keepLoadedLabel",
            "localAsr.keepLoadedDesc",
            self.picker(("keep", index), value, options, cx, move |s, i, _, cx| {
                let api = s.desktop.core.services().local_asr.clone();
                s.model_op(
                    format!("keep-{index}"),
                    async move { Ok(api.set_keep_loaded_secs(runtime, keep[i].0).await?) },
                    |s, _, _| s.refresh_preferences(),
                    cx,
                )
            }),
        ));
        // Linux's native recognizer uses automatic language detection.
        if runtime != Runtime::Generic && !cfg!(target_os = "linux") {
            let mut choices = vec![
                ("", "foundryLanguageAuto"),
                ("zh", "foundryLanguageZh"),
                ("en", "foundryLanguageEn"),
            ];
            if runtime == Runtime::SherpaOnnx {
                choices.extend([
                    ("ja", "sherpaLanguageJa"),
                    ("ko", "sherpaLanguageKo"),
                    ("yue", "sherpaLanguageYue"),
                ])
            }
            let selected = settings.language_hint.as_deref().unwrap_or_default();
            let names = choices
                .iter()
                .map(|(id, key)| (self.t(&format!("localAsr.{key}")), *id == selected))
                .collect::<Vec<_>>();
            let label = names
                .iter()
                .find(|entry| entry.1)
                .map(|v| v.0.clone())
                .unwrap_or_else(|| selected.to_owned().into());
            body = body.child(self.setting(
                "localAsr.foundryLanguageLabel",
                "localAsr.foundryLanguageDesc",
                self.picker(("lang", index), label, names, cx, move |s, i, _, cx| {
                    let hint = choices[i].0.to_string();
                    let api = s.desktop.core.services().local_asr.clone();
                    s.model_op(
                        format!("language-{index}"),
                        async move { Ok(api.set_language_hint(runtime, hint).await?) },
                        |s, _, _| s.refresh_preferences(),
                        cx,
                    )
                }),
            ));
        }
        if runtime == Runtime::Foundry {
            let options = [
                (Source::Auto, "foundryRuntimeSourceAuto"),
                (Source::Nuget, "foundryRuntimeSourceNuget"),
                (Source::OrtNightly, "foundryRuntimeSourceOrtNightly"),
            ];
            let available = options
                .iter()
                .map(|(id, label)| {
                    (
                        self.t(&format!("localAsr.{label}")),
                        settings.runtime_source.unwrap_or_default() == *id,
                    )
                })
                .collect::<Vec<_>>();
            let title = available
                .iter()
                .find(|row| row.1)
                .unwrap_or(&available[0])
                .0
                .clone();
            body = body.child(self.setting(
                "localAsr.foundryRuntimeSourceLabel",
                "localAsr.foundryRuntimeSourceDesc",
                self.picker(
                    "foundry-source",
                    title,
                    available,
                    cx,
                    move |s, i, _, cx| {
                        let api = s.desktop.core.services().local_asr.clone();
                        s.model_op(
                            "source".into(),
                            async move { Ok(api.set_foundry_runtime_source(options[i].0).await?) },
                            |s, _, _| s.refresh_preferences(),
                            cx,
                        );
                    },
                ),
            ))
        }
        body
    }

    fn install_row(
        &self,
        engine: &Engine,
        model: &LocalAsrModel,
        i: usize,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.p;
        let m = &self.settings.models;
        let target = &model.target;
        let key = target.model_id();
        let active = engine.settings.active_model == key;
        let downloading = m.download.get(key);
        let detail_total = m
            .detail
            .as_ref()
            .filter(|d| d.target == *target)
            .and_then(|d| d.info.as_ref().map(|info| info.total_bytes))
            .filter(|total| *total > 0);
        let unit = model
            .size_bytes
            .or(detail_total)
            .map(bytes)
            .unwrap_or_else(|| self.t("localAsr.sizeUnknown").to_string());
        let info = format!(
            "{}  ·  {unit}  ·  {}",
            model.family,
            model.languages.join(", ")
        );
        let chosen = target.clone();
        let progress_body = if let Some((done, total)) = downloading {
            Some(div().pt(dp(9.)).child(progress_bar(*done, *total, p)))
        } else if model.downloaded_bytes > 0 && !model.installed {
            Some(div().pt(dp(9.)).child(progress_bar(
                model.downloaded_bytes,
                model.size_bytes.unwrap_or_default(),
                p,
            )))
        } else {
            None
        };
        let detail_body = m.detail.as_ref().filter(|d| d.target == *target).map(|detail| {
            let mut metadata = col()
                .bg(p.surface)
                .p(dp(12.))
                .rounded(radius::sm())
                .gap(dp(8.));
            if let Some(repo) = &model.repository {
                metadata = metadata.child(paragraph(repo.clone(), 13., p.ink))
            }
            if detail.loading {
                metadata = metadata.child(crate::skeleton::detail_lines("model-detail-skel", p))
            } else if let Some(card) = &detail.card {
                metadata = metadata
                    .child(paragraph(
                        card.description.chars().take(3600).collect::<String>(),
                        12.,
                        p.secondary,
                    ))
                    .child(p.numeric(
                        format!(
                            "↓ {}    ♡ {}",
                            self.lang.number(card.downloads),
                            self.lang.number(card.likes)
                        ),
                        12.,
                        p.muted,
                    ))
            } else {
                metadata = metadata.child(label(self.t("localAsr.hfCardFailed"), 12., p.muted))
            }
            if let Some(info) = &detail.info {
                metadata = metadata
                    .child(p.numeric(bytes(info.total_bytes), 13., p.ink))
                    .child(
                        col()
                            .id(("files", i))
                            .max_h(dp(156.))
                            .overflow_y_scroll()
                            .children(info.files.iter().map(|f| {
                                row()
                                    .h(dp(27.))
                                    .gap(dp(12.))
                                    .flex_shrink_0()
                                    .child(
                                        p.truncated(f.path.clone(), 12., FontWeight::NORMAL, p.text)
                                            .flex_1(),
                                    )
                                    .child(p.numeric(bytes(f.size_bytes), 12., p.muted))
                            })),
                    );
            }
            div().pt(dp(9.)).child(metadata)
        });
        let test_body = m.test.as_ref().filter(|t| t.target == *target).map(|test| {
            // `testStats` templates already carry the `s` suffix
            // (`音频时长 {{audio}}s · 加载 {{load}}s · …`), so the params
            // must be seconds — raw milliseconds here rendered as e.g.
            // "加载 1200s" (1000+ 秒). Mirror the Tauri UI, which divides
            // by 1000 before interpolating.
            let timing = self.lang.fmt(
                "localAsr.testStats",
                &[
                    ("audio", format_duration_s(test.audio_ms)),
                    ("load", format_duration_s(test.load_ms)),
                    ("transcribe", format_duration_s(test.transcribe_ms)),
                    ("backend", test.backend.clone()),
                ],
            );
            div().pt(dp(8.)).child(
                col()
                    .gap(dp(8.))
                    .p(dp(12.))
                    .rounded(radius::sm())
                    .bg(p.surface)
                    .child(paragraph(
                        format!(
                            "{}  {}",
                            self.t("localAsr.testExpected"),
                            test.expected_text
                        ),
                        13.,
                        p.muted,
                    ))
                    .child(paragraph(
                        format!(
                            "{}  {}",
                            self.t("localAsr.testActual"),
                            test.transcribed_text
                        ),
                        13.,
                        p.ink,
                    ))
                    .child(p.tabular(paragraph(timing, 12., p.secondary))),
            )
        });
        let body = col()
            .p(dp(12.))
            .rounded(radius::inner(radius::CARD, 16.))
            .bg(p.bg)
            .flex_shrink_0()
            .child(
                row()
                    .gap(dp(8.))
                    .child(
                        col()
                            .flex_1()
                            .gap(dp(5.))
                            .child(
                                paragraph(model.display_name.clone(), 14., p.ink)
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(p.tabular(paragraph(info, 12., p.muted))),
                    )
                    .when(active, |d| {
                        d.child(
                            p.badge(self.t("localAsr.activeBadge"))
                                .bg(p.subtle)
                                .text_color(p.blue),
                        )
                    })
                    .child(self.status_badge(
                        ("model-status", i),
                        self.t(if model.installed {
                            "localAsr.downloadedBadge"
                        } else {
                            "localAsr.notDownloadedBadge"
                        }),
                        model.installed,
                    ))
                    .child(
                        p.tool(("detail", i), "info", self.t("localAsr.detailsTitle"))
                            .on_press(
                                self.click(cx, move |s, _, cx| s.model_detail(chosen.clone(), cx)),
                            ),
                    ),
            )
            .child(crate::motion::Disclosure {
                id: ("model-progress", i).into(),
                body: progress_body,
            })
            .child(crate::motion::Disclosure {
                id: ("model-detail", i).into(),
                body: detail_body,
            })
            .child(crate::motion::Disclosure {
                id: ("model-test", i).into(),
                body: test_body,
            });
        let button = |action: Operation, label: &'static str, danger: bool| {
            let target = target.clone();
            let name = model.display_name.clone();
            let busy = m.busy.contains(key) && !matches!(action, Operation::Cancel);
            let fg = if danger { p.red } else { p.text };
            let settled = self.t(label);
            let acc_name = if busy {
                self.t("common.loading")
            } else {
                settled.clone()
            };
            let shell = p
                .control((label, i))
                .bg(p.surface)
                .text_color(fg)
                .named(acc_name)
                .when_else(
                    busy,
                    |d| d.opacity(0.45).cursor_default(),
                    |d| {
                        d.on_press(self.click(cx, move |s, w, cx| {
                            if matches!(
                                action,
                                Operation::Cancel | Operation::Remove | Operation::Clean
                            ) {
                                s.confirm_model_action(target.clone(), action, name.clone(), w, cx)
                            } else {
                                s.model_action(target.clone(), action, cx)
                            }
                        }))
                    },
                );
            p.morph((label, i), shell, settled, fg).busy(busy)
        };
        let mut actions = row().pt(dp(9.)).gap(dp(6.)).flex_wrap().justify_end();
        if downloading.is_some() {
            actions = actions.child(button(Operation::Cancel, "localAsr.cancelDownload", false));
        } else if model.installed {
            let folder = target.clone();
            let selected = target.clone();
            let activate = target.clone();
            actions = actions
                .child(
                    p.tool(("folder", i), "folder", self.t("localAsr.revealDir"))
                        .on_press(self.click(cx, move |s, _, cx| {
                            let api = s.desktop.core.services().local_asr.clone();
                            let location = folder.clone();
                            s.work(
                                cx,
                                async move { Ok(api.model_dir(location).await?) },
                                |s, result, cx| match result {
                                    Ok(path) => cx.reveal_path(&path),
                                    Err(e) => s.toast(e.to_string(), true, cx),
                                },
                            );
                        })),
                )
                .child(button(Operation::Remove, "localAsr.delete", true))
                .child(button(Operation::Test, "localAsr.test", false))
                .when(!active, |d| {
                    d.child(
                        p.button(("select", i), self.t("localAsr.setActive"))
                            .on_press(self.click(cx, move |s, _, cx| {
                                s.use_local_model(selected.clone(), false, cx)
                            })),
                    )
                })
                .child(
                    p.primary(("activate", i), self.t("localAsr.setDefault"))
                        .on_press(self.click(cx, move |s, _, cx| {
                            s.use_local_model(activate.clone(), true, cx)
                        })),
                );
        } else {
            if model.downloaded_bytes > 0 {
                actions = actions.child(button(
                    Operation::Clean,
                    "localAsr.cleanupIncomplete",
                    false,
                ))
            }
            if target.runtime == Runtime::Foundry {
                actions = actions.child(button(
                    Operation::Prepare,
                    "localAsr.foundryPrepare",
                    false,
                ))
            } else {
                actions = actions.child(button(
                    Operation::Fetch,
                    if model.downloaded_bytes > 0 {
                        "localAsr.resume"
                    } else {
                        "localAsr.download"
                    },
                    false,
                ))
            }
        }
        body.child(actions)
    }
    pub(super) fn model_library(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let m = &self.settings.models;
        let mut content = col().gap(dp(13.)).child(
            self.group_card("settings.advanced.localAsrTitle")
                .child(paragraph(
                    self.t("settings.advanced.localAsrWarningShort"),
                    12.,
                    p.muted,
                ))
                .child(self.switch_row(
                    "/localAsrFallbackEnabled",
                    "settings.advanced.localAsrFallbackLabel",
                    "settings.advanced.localAsrFallbackDesc",
                    self.prefs.local_asr_fallback_enabled,
                    cx,
                )),
        );
        if let Some(storage) = &m.storage {
            content = content.child(self.storage_settings(storage, cx))
        }
        let Some(first) = m.engines.first() else {
            return content.child(
                self.empty_state(
                    "local-models-unsupported",
                    EmptySize::Card,
                    EmptyKind::NoAccess,
                    self.t("emptyStates.noAccess.localModelsUnsupportedTitle"),
                )
                .icon("cpu")
                .primary(EmptyAction::new(
                    "configure-cloud-from-models",
                    self.t("emptyStates.noAccess.configureCloud"),
                    self.click(cx, |s, _, cx| s.route_settings("services", "asr", cx)),
                )),
            );
        };
        let mirrors = [
            (Mirror::Huggingface, "mirrorHuggingface"),
            (Mirror::HfMirror, "mirrorHfMirror"),
            (Mirror::Modelscope, "mirrorModelscope"),
            (Mirror::GithubRelease, "mirrorGithubRelease"),
        ];
        let values = mirrors
            .iter()
            .map(|(value, key)| {
                (
                    self.t(&format!("localAsr.{key}")),
                    *value == first.settings.mirror,
                )
            })
            .collect::<Vec<_>>();
        let label = values.iter().find(|v| v.1).unwrap_or(&values[0]).0.clone();
        let mirror = self.picker("download-source", label, values, cx, move |s, i, _, cx| {
            let api = s.desktop.core.services().local_asr.clone();
            s.model_op(
                "mirror".into(),
                async move { Ok(api.set_mirror(mirrors[i].0).await?) },
                |s, _, _| s.refresh_preferences(),
                cx,
            )
        });
        let mut filters = vec![(self.t("localAsr.allEngines"), m.filter.is_none())];
        let engines = m
            .engines
            .iter()
            .map(|e| e.settings.runtime)
            .collect::<Vec<_>>();
        for engine in &m.engines {
            filters.push((
                self.provider_label_for_models(engine.settings.runtime),
                m.filter == Some(engine.settings.runtime),
            ));
        }
        let title = filters
            .iter()
            .find(|v| v.1)
            .unwrap_or(&filters[0])
            .0
            .clone();
        let picker = self.picker("filter-models", title, filters, cx, move |s, i, _, cx| {
            s.settings.models.filter = i
                .checked_sub(1)
                .and_then(|index| engines.get(index).copied());
            cx.notify()
        });
        content = content
            .child(
                self.group_card("localAsr.downloadSettingsTitle")
                    .child(self.setting("localAsr.mirrorLabel", "localAsr.mirrorDesc", mirror))
                    .child(self.setting("localAsr.engineLabel", "", picker)),
            )
            .child(crate::motion::Disclosure {
                id: "models-preparing-banner".into(),
                body: m
                    .preparing
                    .as_ref()
                    .map(|text| paragraph(text.clone(), 13., p.blue)),
            });
        let segments = p.segments();
        let tabs = segments.track().children(
            [
                ("localAsr.catalogTitle", false),
                ("localAsr.downloadedBadge", true),
            ]
            .into_iter()
            .map(|(key, value)| {
                segments
                    .item(key, self.t(key), m.library == value)
                    .on_press(self.click(cx, move |s, _, cx| {
                        s.settings.models.library = value;
                        cx.notify()
                    }))
            }),
        );
        content = content.child(
            row().justify_between().child(tabs).child(
                p.tool("reload-models", "refresh", self.t("localAsr.reloadCatalog"))
                    .on_press(self.click(cx, |s, _, cx| s.fetch_models(cx))),
            ),
        );
        for (index, engine) in m
            .engines
            .iter()
            .enumerate()
            .filter(|(_, e)| m.filter.is_none_or(|r| r == e.settings.runtime))
        {
            let mut section = self.engine_options(engine, index, cx).gap(dp(8.));
            let mut count = 0;
            for (i, model) in engine.models.iter().enumerate() {
                if m.library && !model.installed && model.downloaded_bytes == 0 {
                    continue;
                }
                section = section.child(self.install_row(engine, model, index * 1000 + i, cx));
                count += 1
            }
            if count == 0 {
                section = section.child(
                    self.empty_state(
                        format!("local-models-empty-{index}"),
                        EmptySize::Page,
                        EmptyKind::FirstUse,
                        self.t("emptyStates.firstUse.localModelsTitle"),
                    )
                    .description(self.t("emptyStates.firstUse.localModelsDesc"))
                    .wireframe(Wireframe::LocalModels)
                    .min_h(dp(210.))
                    .primary(EmptyAction::new(
                        ("browse-models", index),
                        self.t("emptyStates.firstUse.localModelsDownload"),
                        self.click(cx, |s, _, cx| {
                            s.settings.models.library = false;
                            cx.notify();
                        }),
                    )),
                );
            }
            content = content.child(section)
        }
        content
    }
    fn provider_label_for_models(&self, runtime: Runtime) -> SharedString {
        self.t(engine_title(runtime))
    }
}

/// Milliseconds → seconds for `{{audio}}s`-style templates: one decimal place,
/// trailing `.0` dropped (`3642ms → "3.6"`, `1200ms → "1.2"`, `40ms → "0"`).
fn format_duration_s(ms: u64) -> String {
    let text = format!("{:.1}", ms as f64 / 1000.0);
    text.strip_suffix(".0").map(str::to_owned).unwrap_or(text)
}

#[cfg(test)]
mod duration_format_tests {
    use super::format_duration_s;

    #[test]
    fn milliseconds_render_as_seconds_not_thousands_of_seconds() {
        assert_eq!(format_duration_s(3_642), "3.6");
        assert_eq!(format_duration_s(1_200), "1.2");
        assert_eq!(format_duration_s(1_000), "1");
        assert_eq!(format_duration_s(40), "0");
        assert_eq!(format_duration_s(0), "0");
    }
}

fn engine_title(runtime: Runtime) -> &'static str {
    match runtime {
        Runtime::Foundry => "localAsr.foundryTitle",
        Runtime::SherpaOnnx if cfg!(target_os = "linux") => {
            "settings.providers.presets.asrSherpaOnnxLocal"
        }
        Runtime::SherpaOnnx => "localAsr.sherpaTitle",
        Runtime::Generic => "localAsr.qwenTitle",
    }
}
