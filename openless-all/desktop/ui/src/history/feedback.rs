use super::*;
use crate::actions::Field;
use std::time::Duration;

impl Workspace {
    pub(super) fn repolish(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.history.pending.is_some() {
            return;
        }
        let Some(record) = self
            .records
            .iter()
            .find(|r| r.id == id && !r.raw_transcript.trim().is_empty())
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
            raw_text: record.raw_transcript.clone(),
            style_pack_id: (!pack.is_empty()).then_some(pack.clone()),
            front_app: record.app_name.clone(),
        };
        let title = selected.map_or_else(
            || self.t("history.repolish.retryResultTitle"),
            |p| self.style_label(p),
        );
        let core = self.desktop.core.clone();
        self.history.pending = Some(Pending::Polish);
        let generation = self.history.generation;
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
            move |s, result, _| {
                if generation != s.history.generation {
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
                    }
                    Err(e) => {
                        log::warn!("[openless:repolish] {e}");
                        state.error = Some(if e.is::<tokio::time::error::Elapsed>() {
                            s.lang.t("history.repolish.timeout")
                        } else {
                            e.to_string().into()
                        });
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
        let core = self.desktop.core.clone();
        let pack = (!preview.pack.is_empty()).then(|| preview.pack.clone());
        let text = preview.text.to_string();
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
                        s.toast(s.t("common.saved"), false, cx);
                    }
                    Err(error) => s.toast(
                        crate::error_map::map_toast(
                            &s.lang,
                            ErrorScope::History,
                            &error.to_string(),
                        ),
                        true,
                        cx,
                    ),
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
        let token = source.token.clone();
        let id = id.to_owned();
        self.dialog(
            self.t("historyLearning.title"),
            self.t("historyLearning.original"),
            self.t("historyLearning.review"),
            vec![Field::new(self.t("historyLearning.corrected"), source.original_text).lines(7)],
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
        self.on_cancel(move || cancel.cancel_history_learning(&source.token));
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
                .max_h(dp(135.))
                .gap(dp(5.))
                .child(label(self.t("historyLearning.vocabulary"), 13., p.muted))
                .child(col().id("learning").overflow_y_scroll().children(
                    result.candidates.iter().enumerate().map(|(i, candidate)| {
                        let key = candidate.id.clone();
                        let token = token.clone();
                        row()
                            .gap(dp(8.))
                            .py(dp(3.))
                            .child(
                                label(
                                    format!("{} → {}", candidate.pattern, candidate.replacement),
                                    14.,
                                    p.text,
                                )
                                .flex_1()
                                .overflow_hidden(),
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
                                    if accept
                                        && let Err(e) =
                                            s.desktop.core.accept_history_learning(&token, &key)
                                    {
                                        s.toast(e.to_string(), true, cx);
                                        return;
                                    }
                                    if let Some((_, _, data)) = &mut s.history.learning {
                                        data.candidates.retain(|c| c.id != key);
                                        if data.candidates.is_empty() {
                                            s.desktop.core.cancel_history_learning(&token);
                                            s.history.learning = None;
                                        }
                                    }
                                    cx.notify();
                                }))
                            }))
                    }),
                )),
        )
    }
    pub(super) fn materials_for(&self, ws: &Entity<Workspace>, r: &DictationSession) -> Div {
        let p = self.p;
        let mut image = 0;
        let mut cache = self.history.material_paths.borrow_mut();
        col()
            .gap(dp(7.))
            .pt(dp(10.))
            .border_t_1()
            .border_color(p.line)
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
                let path = if let Some(file) = reference.stored_file.as_deref() {
                    let cache_key = (r.id.clone(), reference.sequence);
                    cache
                        .entry(cache_key)
                        .or_insert_with(|| {
                            openless_core::history::history_material_file_path(
                                self.desktop.core.data_dir(),
                                &r.id,
                                file,
                            )
                            .filter(|path| {
                                path.ancestors().take(3).all(|p| !p.is_symlink()) && path.is_file()
                            })
                        })
                        .clone()
                } else {
                    None
                };
                row()
                    .gap(dp(8.))
                    .p(dp(8.))
                    .rounded(radius::md())
                    .bg(p.surface)
                    .child(paragraph(print.clone(), 13., p.text).flex_1().line_clamp(3))
                    .when_some(path, |d, path| {
                        let id = r.id.clone();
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
                                    .on_press(Self::ws_click(ws, move |_, _, cx| {
                                        cx.open_with_system(&path)
                                    })),
                                )
                                .child(
                                    p.tool_in(
                                        ("delete-image", idx),
                                        "trash",
                                        self.t("history.deleteCopiedImage"),
                                        group,
                                        Placement::Top,
                                    )
                                    .on_press(Self::ws_click(ws, move |s, w, cx| {
                                        let target = id.clone();
                                        s.destructive(
                                            s.t("history.deleteCopiedImage"),
                                            s.lang.fmt(
                                                "history.confirmDeleteCopiedImage",
                                                &[("label", print.to_string())],
                                            ),
                                            s.t("common.delete"),
                                            w,
                                            cx,
                                            move |s, _, cx| {
                                                let core = s.desktop.core.clone();
                                                let id = target.clone();
                                                s.save_dialog(
                                                    cx,
                                                    async move {
                                                        Ok(core
                                                            .delete_history_reference_image(
                                                                &id, seq,
                                                            )?)
                                                    },
                                                    |s, _, cx| {
                                                        s.history.material_paths.borrow_mut().clear();
                                                        s.toast(
                                                            s.t("common.deleted"),
                                                            false,
                                                            cx,
                                                        )
                                                    },
                                                );
                                            },
                                        );
                                    })),
                                ),
                        )
                    })
            }))
    }
}
