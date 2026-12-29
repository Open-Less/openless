use super::*;
use crate::actions::Field;
use std::time::Duration;

pub(super) fn evict_oldest_cache_entry<V>(
    map: &mut std::collections::HashMap<String, V>,
    key: &str,
) {
    if !map.contains_key(key)
        && map.len() >= 32
        && let Some(evict) = map.keys().next().cloned()
    {
        map.remove(&evict);
    }
}

impl Workspace {
    pub(crate) fn saved_polish_for(&self, id: &str) -> Option<&Polished> {
        self.history.saved_polishes.get(id).and_then(|v| v.first())
    }

    pub(crate) fn save_background_polish(&mut self, id: &str, polished: Polished) {
        evict_oldest_cache_entry(&mut self.history.saved_polishes, id);
        let entries = self
            .history
            .saved_polishes
            .entry(id.to_owned())
            .or_default();
        entries.retain(|r| r.text != polished.text || r.pack != polished.pack);
        entries.insert(0, polished);
        entries.truncate(8);
    }

    pub(crate) fn open_polished_record(
        &mut self,
        id: &str,
        polished: Polished,
        cx: &mut Context<Self>,
    ) {
        self.save_background_polish(id, polished.clone());
        self.open_record_by_id(id, cx);
        if self.selected.as_deref() == Some(id) {
            let state = self.history.polish.get_or_insert_with(|| Polishing {
                pack: polished.pack.clone(),
                results: Vec::new(),
                error: None,
            });
            state.pack = polished.pack.clone();
            if state
                .results
                .first()
                .is_none_or(|r| r.text != polished.text || r.pack != polished.pack)
            {
                state.results.insert(0, polished);
            }
            self.history.tab = Tab::Polish;
            self.history.content.set_offset(Point::default());
            cx.notify();
        }
    }

    pub(super) fn repolish(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.history.pending.is_some() {
            return;
        }
        let Some(record) = self
            .records
            .iter()
            .find(|r| r.id == id && !original_transcript(r).is_empty())
        else {
            return;
        };
        let Some(state) = &mut self.history.polish else {
            return;
        };
        let pack = state.pack.clone();
        let selected = self.styles.iter().find(|s| s.enabled && s.id == pack);
        if !pack.is_empty() && selected.is_none() {
            return;
        }
        state.error = None;
        let request = openless_core::RepolishRequest {
            raw_text: original_transcript(record).to_owned(),
            style_pack_id: (!pack.is_empty()).then_some(pack.clone()),
            front_app: record.app_name.clone(),
        };
        let title = selected.map_or_else(
            || self.t("history.repolish.retryResultTitle"),
            |p| self.style_label(p),
        );
        let core = self.desktop.core.clone();
        let target_id = id.to_owned();
        self.history.pending = Some(Pending::Polish);
        let generation = self.history.generation;
        let progress_id = self.start_progress_toast(self.t("desktop.repolishing"), cx);
        cx.notify();
        self.work(
            cx,
            async move {
                Ok(tokio::time::timeout(
                    Duration::from_secs(30),
                    core.services().auxiliary.repolish(request),
                )
                .await??)
            },
            move |s, result, cx| {
                if generation != s.history.generation {
                    let open_id = target_id.clone();
                    match result {
                        Ok(text) => {
                            let polished = Polished {
                                text: text.clone().into(),
                                pack: pack.clone(),
                                title: title.clone(),
                            };
                            s.save_background_polish(&open_id, polished.clone());
                            let done_msg = s.t("desktop.repolishDone");
                            let text_preview: String = text.chars().take(120).collect();
                            let open_cb: crate::toast::ToastCallback =
                                std::rc::Rc::new(move |s, _, cx| {
                                    s.open_polished_record(&open_id, polished.clone(), cx);
                                });
                            let _ = s.finish_progress_toast(
                                progress_id,
                                done_msg.clone(),
                                crate::toast::ToastTone::Done,
                                Some(crate::toast::ToastAction {
                                    label: s.t("desktop.viewRecord"),
                                    callback: open_cb.clone(),
                                }),
                                cx,
                            );
                            let spec = crate::notifications::NotificationSpec::new(
                                done_msg,
                                text_preview,
                                crate::notifications::NotifKind::Success,
                            )
                            .action(
                                crate::notifications::NotifAction::primary(
                                    s.t("desktop.viewRecord"),
                                    open_cb,
                                ),
                            );
                            s.notify(spec, cx);
                        }
                        Err(e) => {
                            let detail = if e.is::<tokio::time::error::Elapsed>() {
                                s.lang.t("history.repolish.timeout")
                            } else if let Some(err) =
                                e.downcast_ref::<openless_core::BackendError>()
                            {
                                crate::error_map::format_provider_error(&s.lang, err)
                            } else {
                                let sanitized =
                                    openless_core::BackendError::sanitize_detail(&e.to_string());
                                crate::error_map::map_error(
                                    &s.lang,
                                    ErrorScope::Generic,
                                    &sanitized,
                                )
                                .description
                            };
                            log::warn!(
                                "[openless:repolish] {}",
                                openless_core::BackendError::sanitize_detail(&e.to_string())
                            );
                            let _ = s.finish_progress_toast(
                                progress_id,
                                s.t("emptyStates.failed.repolishTitle"),
                                crate::toast::ToastTone::Error,
                                None,
                                cx,
                            );
                            let spec = crate::notifications::NotificationSpec::new(
                                s.t("emptyStates.failed.repolishTitle"),
                                detail,
                                crate::notifications::NotifKind::Error,
                            )
                            .action(
                                crate::notifications::NotifAction::primary(
                                    s.t("desktop.viewRecord"),
                                    std::rc::Rc::new(move |s, _, cx| {
                                        s.open_record_by_id(&open_id, cx);
                                    }),
                                ),
                            );
                            s.notify(spec, cx);
                        }
                    }
                    return;
                }
                s.history.pending = None;
                let Some(state) = &mut s.history.polish else {
                    return;
                };
                match result {
                    Ok(text) => {
                        state.results.insert(
                            0,
                            Polished {
                                text: text.into(),
                                pack,
                                title,
                            },
                        );
                        s.history.content.set_offset(Point::default());
                        let _ = s.finish_progress_toast(
                            progress_id,
                            s.t("desktop.repolishDone"),
                            crate::toast::ToastTone::Done,
                            None,
                            cx,
                        );
                    }
                    Err(e) => {
                        let detail = if e.is::<tokio::time::error::Elapsed>() {
                            s.lang.t("history.repolish.timeout")
                        } else if let Some(err) = e.downcast_ref::<openless_core::BackendError>() {
                            crate::error_map::format_provider_error(&s.lang, err)
                        } else {
                            let sanitized =
                                openless_core::BackendError::sanitize_detail(&e.to_string());
                            crate::error_map::map_error(&s.lang, ErrorScope::Generic, &sanitized)
                                .description
                        };
                        log::warn!(
                            "[openless:repolish] {}",
                            openless_core::BackendError::sanitize_detail(&e.to_string())
                        );
                        state.error = Some(detail);
                        let _ = s.finish_progress_toast(
                            progress_id,
                            s.t("emptyStates.failed.repolishTitle"),
                            crate::toast::ToastTone::Error,
                            None,
                            cx,
                        );
                    }
                }
            },
        )
    }
    pub(super) fn apply_note(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.history.pending.is_some() {
            return;
        }
        let Some(preview) = self
            .history
            .polish
            .as_ref()
            .and_then(|v| v.results.get(index))
        else {
            return;
        };
        let Some(id) = self.selected.clone() else {
            return;
        };
        let previous = self
            .records
            .iter()
            .find(|r| r.id == id)
            .map(|r| (r.final_text.clone(), r.style_pack_id.clone()));
        let core = self.desktop.core.clone();
        let pack = (!preview.pack.is_empty()).then(|| preview.pack.clone());
        let text = preview.text.to_string();
        let undo_id = id.clone();
        let generation = self.history.generation;
        self.history.pending = Some(Pending::Apply);
        self.work(
            cx,
            async move {
                Ok(tokio::task::spawn_blocking(move || {
                    core.apply_history_repolish(&id, text, pack)
                })
                .await??)
            },
            move |s, result, cx| {
                if generation != s.history.generation {
                    return;
                }
                s.history.pending = None;
                match result {
                    Ok(_) => {
                        s.history.tab = Tab::Result;
                        s.history.polish = None;
                        s.history.saved_polishes.remove(&undo_id);
                        if let Some((prev_text, prev_pack)) = previous {
                            let undo_id = undo_id.clone();
                            s.toast_undo(
                                s.t("desktop.repolishApplied"),
                                std::rc::Rc::new(move |s, _, cx| {
                                    let core = s.desktop.core.clone();
                                    let id = undo_id.clone();
                                    let text = prev_text.clone();
                                    let pack = prev_pack.clone();
                                    s.work(
                                        cx,
                                        async move {
                                            Ok(tokio::task::spawn_blocking(move || {
                                                core.apply_history_repolish(&id, text, pack)
                                            })
                                            .await??)
                                        },
                                        |s, res, cx| {
                                            if res.is_err() {
                                                s.toast(s.t("desktop.saveFailed"), true, cx);
                                            }
                                        },
                                    );
                                }),
                                cx,
                            );
                        } else {
                            s.toast(s.t("desktop.repolishApplied"), false, cx);
                        }
                    }
                    Err(error) => {
                        log::warn!("[openless:apply_note] {error}");
                        let msg = s.t("desktop.saveFailed");
                        if let Some(state) = &mut s.history.polish {
                            state.error = Some(msg);
                        } else {
                            s.toast(msg, true, cx);
                        }
                    }
                }
            },
        );
        cx.notify()
    }
    pub(super) fn learn(&mut self, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        let core = self.desktop.core.clone();
        if let Some((_, token, _)) = self.history.learning.take() {
            core.cancel_history_learning(&token);
        }
        let source = match core.begin_history_learning(id) {
            Ok(v) => v,
            Err(_) => {
                self.toast(self.t("historyLearning.unavailable"), true, cx);
                return;
            }
        };
        let token = source.feedback_id.clone();
        let id = id.to_owned();
        self.dialog(
            crate::actions::DialogSpec::new(
                self.t("historyLearning.title"),
                self.t("historyLearning.original"),
                self.t("historyLearning.review"),
            )
            .fields(vec![
                Field::new(self.t("historyLearning.corrected"), source.original_text).lines(7),
            ]),
            w,
            cx,
            move |s, content, _, cx| {
                let token = token.clone();
                let id = id.clone();
                let learn_vocabulary = s.prefs.vocabulary_learning_enabled;
                let learn_expression = s.prefs.expression_learning_enabled;
                let worker = core.clone();
                let target = token.clone();
                s.save_dialog(
                    cx,
                    async move {
                        Ok(worker.submit_history_learning(
                            &token,
                            content.into_iter().next().unwrap_or_default(),
                            learn_vocabulary,
                            learn_expression,
                        )?)
                    },
                    move |s, value, cx| {
                        if value.expression_recorded {
                            s.toast(s.t("historyLearning.expressionRecorded"), false, cx);
                        }
                        if value.candidates.is_empty() {
                            s.desktop.core.cancel_history_learning(&target);
                            if !value.expression_recorded {
                                s.history.learning_done = Some(id);
                            }
                        } else {
                            s.history.learning_done = None;
                            s.history.learning = Some((id, target, value));
                        }
                    },
                );
            },
        );
        let cancel = self.desktop.core.clone();
        self.on_cancel(move || cancel.cancel_history_learning(&source.feedback_id));
    }

    pub(super) fn learning(&self, id: &str, cx: &Context<Self>) -> Option<Div> {
        if self.history.learning_done.as_deref() == Some(id) && self.history.learning.is_none() {
            return Some(
                col().flex_shrink_0().child(
                    self.empty_state(
                        "history-learning-all-done",
                        EmptySize::Card,
                        EmptyKind::AllDone,
                        self.t("emptyStates.allDone.historyLearningTitle"),
                    )
                    .icon("circle-check"),
                ),
            );
        }
        let (_, token, result) = self
            .history
            .learning
            .as_ref()
            .filter(|(key, _, _)| key == id)?;
        let p = self.p;
        Some(
            col()
                .max_h(dp(160.))
                .gap(dp(5.))
                .child(label(self.t("historyLearning.vocabulary"), 13., p.muted))
                .when_some(self.history.learning_error.clone(), |d, err| {
                    d.child(paragraph(err, 12.5, p.red))
                })
                .child(
                    OverlayScroll::new(
                        "learning",
                        p,
                        col().children(result.candidates.iter().enumerate().map(
                            |(i, candidate)| {
                                let key = candidate.id.clone();
                                let token = token.clone();
                                row()
                                    .flex_shrink_0()
                                    .gap(dp(8.))
                                    .py(dp(3.))
                                    .child(
                                        p.truncated(
                                            format!(
                                                "{} → {}",
                                                candidate.pattern, candidate.replacement
                                            ),
                                            14.,
                                            FontWeight::NORMAL,
                                            p.text,
                                        )
                                        .flex_1(),
                                    )
                                    .children([false, true].into_iter().map(|accept| {
                                        let key = key.clone();
                                        let token = token.clone();
                                        let title = self.t(if accept {
                                            "historyLearning.acceptWord"
                                        } else {
                                            "historyLearning.ignoreWord"
                                        });
                                        let button = if accept {
                                            p.primary(("accept", i), title)
                                        } else {
                                            p.button(("ignore", i), title)
                                        };
                                        button.on_press(self.click(cx, move |s, _, cx| {
                                            s.history.learning_error = None;
                                            if accept
                                                && let Err(e) = s
                                                    .desktop
                                                    .core
                                                    .accept_history_learning(&token, &key)
                                            {
                                                s.history.learning_error =
                                                    Some(e.to_string().into());
                                                cx.notify();
                                                return;
                                            }
                                            if let Some((_, _, data)) = &mut s.history.learning {
                                                data.candidates.retain(|c| c.id != key);
                                                if data.candidates.is_empty() {
                                                    s.desktop.core.cancel_history_learning(&token);
                                                    s.history.learning = None;
                                                    s.history.learning_error = None;
                                                }
                                            }
                                            cx.notify();
                                        }))
                                    }))
                            },
                        )),
                    )
                    .surface(p.card)
                    .fit_content(),
                ),
        )
    }
    pub(super) fn inspect_materials(
        &mut self,
        id: String,
        references: Vec<openless_core::HistoryReference>,
        cx: &mut Context<Self>,
    ) {
        self.history.materials_inspected = true;
        let generation = self.history.generation;
        let revision = self.history.materials_revision;
        let root = self.desktop.core.data_dir().to_owned();
        let lookup_id = id.clone();
        self.work(
            cx,
            async move {
                Ok(tokio::task::spawn_blocking(move || {
                    openless_core::recording_retention::resolve_history_materials(
                        &root,
                        &lookup_id,
                        &references,
                    )
                })
                .await?)
            },
            move |s, result, _| {
                if s.history.generation == generation
                    && s.history.materials_revision == revision
                    && s.selected.as_deref() == Some(id.as_str())
                    && let Ok(resolved) = result
                {
                    let had_any = s
                        .history
                        .verified_materials
                        .iter()
                        .any(|(entry_id, _)| entry_id == &id);
                    if had_any || !resolved.is_empty() {
                        s.history
                            .verified_materials
                            .retain(|(entry_id, _)| entry_id != &id);
                        for (sequence, _) in resolved {
                            s.history.verified_materials.insert((id.clone(), sequence));
                        }
                        s.history.materials_revision = s.history.materials_revision.wrapping_add(1);
                    }
                }
            },
        )
    }

    fn preview_material(
        &mut self,
        id: String,
        sequence: u32,
        file_name: String,
        cx: &mut Context<Self>,
    ) {
        let root = self.desktop.core.data_dir().to_owned();
        let lookup_id = id.clone();
        self.work(
            cx,
            async move {
                Ok(tokio::task::spawn_blocking(move || {
                    openless_core::recording_retention::locate_history_material(
                        &root, &lookup_id, &file_name,
                    )
                })
                .await?)
            },
            move |s, result, cx| {
                if let Ok(Some(path)) = result {
                    cx.open_with_system(&path);
                } else if s.history.verified_materials.remove(&(id, sequence)) {
                    s.history.materials_revision = s.history.materials_revision.wrapping_add(1);
                }
            },
        );
    }

    pub(super) fn materials_for(&self, ws: &Entity<Workspace>, r: &DictationSession) -> Div {
        let p = self.p;
        let mut image = 0;
        col()
            .gap(dp(7.))
            .pt(dp(10.))
            .border_t_1()
            .border_color(p.hairline())
            .child(label(self.t("history.copiedContent"), 12., p.muted))
            .children(r.references.iter().enumerate().map(|(idx, reference)| {
                let print = if reference.kind == openless_core::types::HistoryReferenceKind::Image {
                    image += 1;
                    image_label(
                        self.lang,
                        reference.image_index.filter(|n| *n > 0).unwrap_or(image),
                    )
                } else {
                    reference
                        .text
                        .clone()
                        .or_else(|| reference.url.clone())
                        .or_else(|| reference.name.clone())
                        .unwrap_or_default()
                        .into()
                };
                let stored_file = reference
                    .stored_file
                    .as_deref()
                    .filter(|_| {
                        self.history
                            .verified_materials
                            .contains(&(r.id.clone(), reference.sequence))
                    })
                    .map(str::to_owned);
                row()
                    .gap(dp(8.))
                    .p(dp(8.))
                    .rounded(radius::md())
                    .bg(p.surface)
                    .child(match reference.kind {
                        openless_core::HistoryReferenceKind::File
                        | openless_core::HistoryReferenceKind::Directory => {
                            SemanticText::path(print.clone())
                                .label(p, 13., FontWeight::NORMAL, p.text)
                                .flex_1()
                        }
                        openless_core::HistoryReferenceKind::Text => {
                            paragraph(print.clone(), 13., p.text).flex_1()
                        }
                        _ => p
                            .truncated(print.clone(), 13., FontWeight::NORMAL, p.text)
                            .flex_1(),
                    })
                    .when_some(stored_file, |d, file_name| {
                        let id = r.id.clone();
                        let preview_id = r.id.clone();
                        let seq = reference.sequence;
                        let group: SharedString = format!("history-img-{idx}").into();
                        d.child(
                            row()
                                .hover_group(group.clone())
                                .gap(dp(8.))
                                .child(
                                    p.tool_in(
                                        ("view-image", idx),
                                        "image",
                                        self.lang.fmt(
                                            "history.previewCopiedImage",
                                            &[("label", print.to_string())],
                                        ),
                                        group.clone(),
                                        Placement::Top,
                                    )
                                    .rounded(radius::sm())
                                    .on_press(Self::ws_click(ws, move |s, _, cx| {
                                        s.preview_material(
                                            preview_id.clone(),
                                            seq,
                                            file_name.clone(),
                                            cx,
                                        )
                                    })),
                                )
                                .child(Popconfirm::new(
                                    SharedString::from(format!("remove-material-{id}-{seq}")),
                                    p,
                                    p.tool_in(
                                        ("delete-image", idx),
                                        "trash",
                                        self.t("history.deleteCopiedImage"),
                                        group,
                                        Placement::Top,
                                    ),
                                    self.lang.fmt(
                                        "history.confirmDeleteCopiedImage",
                                        &[("label", print.to_string())],
                                    ),
                                    self.t("common.delete"),
                                    self.t("common.cancel"),
                                    Self::ws_click(ws, move |s, _, cx| {
                                        if s.selected.as_ref() != Some(&id) {
                                            return;
                                        }
                                        let core = s.desktop.core.clone();
                                        let target = id.clone();
                                        let removed = id.clone();
                                        s.work(
                                            cx,
                                            async move {
                                                Ok(tokio::task::spawn_blocking(move || {
                                                    core.delete_history_reference_image(
                                                        &target, seq,
                                                    )
                                                })
                                                .await??)
                                            },
                                            move |s, result, cx| match result {
                                                Ok(_) => {
                                                    s.history
                                                        .verified_materials
                                                        .remove(&(removed, seq));
                                                    s.history.materials_inspected = false;
                                                    s.history.materials_revision = s
                                                        .history
                                                        .materials_revision
                                                        .wrapping_add(1);
                                                    s.toast(s.t("common.deleted"), false, cx);
                                                }
                                                Err(error) => s.toast(error.to_string(), true, cx),
                                            },
                                        );
                                    }),
                                )),
                        )
                    })
            }))
    }
}
